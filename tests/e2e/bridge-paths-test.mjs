// NAME BRIDGE, end to end for every network: an external name is bound to a JJ address, then a message, a mail and a payment sent
// to that NAME (jjnet msg-send / mail-send / send) arrive at the right JJ wallet. Networks: ENS (.eth), Basenames (.base.eth), Kaia (.kaia),
// Unstoppable Domains on Polygon (.polygon) and on Ethereum (.x), Solana Name Service (.sol).
// Plus the negative paths: unbound name, the name changes hands (on the registry or on the address record), expiry, a signature reused
// for another name, older records replayed (also after an unbind), a signature of the wrong network type, upper case and Unicode
// homographs, an RPC that lies, hangs or returns malformed data, an outage while the name changes hands, the re-check ("cache") period,
// a node joining later, and the /bridge page.
// All reads go to MOCK RPC servers inside this test; the test decides who owns which name. No outside network in the default run.
// Ports: nodes 7700-7704 (gateways 7710-7714), mock RPCs 7720-7739. Optional live part (--live): node 7705 (gateway 7715) reads real networks.
// Lines marked KNOWN DEFECT are real findings; they are printed and not counted as failures. (None at the moment: the six found here were fixed by
// PR #31 and are now ordinary checks of the fixed behaviour: registry owner, expiry, tombstones, majority of endpoints, suspension, malformed replies.)
// Usage: node tests/e2e/bridge-paths-test.mjs [--live]
import { spawn, spawnSync } from 'node:child_process';
import http from 'node:http';
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { UNIT } from './lib/protocol.mjs';
import { readAddress } from './lib/address.mjs';
import { joinArgs } from './lib/rules.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), TOOL = bin('bridge-tool'), JJNET = bin('jjnet');
const LIVE = process.argv.includes('--live');
const tmp = mkdtempSync(join(tmpdir(), 'jj-bridge-paths-')), procs = new Map();
let passed = 0, failed = 0, known = 0;
const check = (name, cond, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
// cond = the CORRECT behaviour. While the defect is present it prints KNOWN DEFECT (not a failure); once fixed it counts as ok.
const knownDefect = (name, cond, why, extra = '') => { if (cond) { passed++; console.log('  ok     ' + name + '  (was a known defect; it passes now: remove the mark)'); } else { known++; console.log('  KNOWN DEFECT  ' + name + '  -> ' + why + (extra ? '  ' + extra : '')); } };
const note = (text) => console.log('         ' + text);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return r.ok ? await r.json() : null; } catch { return null; } };
// status and body even when the answer is not 2xx (a suspended binding is answered 503 with its record but without the address)
const raw = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(5000) }); return { code: r.status, body: await r.json().catch(() => null) }; } catch { return { code: 0, body: null }; } };
const post = async (url, body, ms = 15000) => { try { const r = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body), signal: AbortSignal.timeout(ms) }); return await r.json(); } catch { return null; } };
const u = (port) => 'http://127.0.0.1:' + port;
const tool = (...a) => spawnSync(TOOL, a, { encoding: 'utf8' }).stdout.trim();
const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const until = async (cond, timeout) => { const t = Date.now(); while (Date.now() - t < timeout) { if (await cond()) return Date.now() - t; await sleep(300); } return -1; };
const ready = (port) => until(async () => !!(await get(u(port) + '/tip')), 30000);
const start = (port, options, dir = 'v' + port) => { const d = join(tmp, dir); mkdirSync(d, { recursive: true }); const s = spawn(NODE, ['--port', String(port), '--name', 'd' + port, '--data', d, '--discovery-interval', '2', '--peer-interval', '2', '--difficulty', '8', ...options], { stdio: 'ignore' }); procs.set(port, s); return s; };
// wallet commands through the one program (jjnet). Asynchronous on purpose: the mock RPCs live in this process and must keep answering meanwhile.
const PASSWORD = 'test-password\n';
const cli = (keystore, node, ...a) => new Promise((resolve) => {
  const p = spawn(JJNET, [...a, '--keystore', join(tmp, keystore + '.json'), '--node', node], { stdio: ['pipe', 'pipe', 'pipe'] });
  let out = ''; p.stdout.on('data', (d) => { out += d; }); p.stderr.on('data', (d) => { out += d; }); p.stdin.on('error', () => {});
  const timer = setTimeout(() => p.kill(), 120000);
  p.on('close', (code) => { clearTimeout(timer); resolve({ code, out }); });
  p.stdin.end(PASSWORD + PASSWORD);
});
// runs a read command until its output matches (messages travel between nodes)
const readUntil = async (keystore, node, command, re, ms = 25000) => { const t = Date.now(); let last = ''; while (Date.now() - t < ms) { last = (await cli(keystore, node, command)).out; if (re.test(last)) return { ok: true, out: last }; await sleep(1000); } return { ok: false, out: last }; };

// ---------------------------------------------------------------- mock chains (shared state) and mock RPC servers (one set per node)
const ENS_REG = '0x00000000000c2e074ec69a0dfb2997ba6c7d2e1e', BASE_REG = '0xb94704422c2a1e396835a571837aa5ae53285a95', KAIA_REG = '0x0892ed3424851d2bab4ac1091fa93c9851eb5d7d';
const UD_POLYGON = '0xa9a6a3626993d487d2dbda3173cf58ca1a9d9e9f', UD_ETHEREUM = '0x049aba7510f45ba5b64ea9e658e342f904db358d', UD_LEGACY = '0xd1e5b0ff1287aa9f9a268759062e4ab08b9dacbe';
const RESOLVER = '0x' + 'c0'.repeat(20), SEL_OWNER = '02571be3';          // owner(bytes32) on an ENS-style registry; every other registry call is answered as resolver(bytes32)
// base registrars (nameExpires(uint256 labelhash), any selector is answered as that) and the ENS NameWrapper (ownerOf(uint256 node)); same addresses as bridge.rs
const REGISTRAR_OF = { eth: '0x57f1887a8bf19b14fc0df6fd9b2acc9af147ea85', base: '0x03c4738ee98ae44591e1a4a4f3cab6641d95dd9a', kaia: '0x0345b51bd06b0993a6b56890308f5830f04f9498' };
const WRAPPER = '0xd4416b13d2b3a9abae7acd5d6c2bbdbe25686401', FUTURE = Math.floor(Date.now() / 1000) + 365 * 86400;
const ROOT_LABELS = { eth: 1, base: 2, kaia: 1 };          // labels in the root: .eth, .base.eth, .klay
const NAME_PROGRAM = 'namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX', ROOT_SOL = '58PwtjSDuFHuUkYjH9BYnnQKHfwo9reZhC2zMJv9JPkx';
const ENS_REGISTRY_OF = { eth: ENS_REG, base: BASE_REG, kaia: KAIA_REG };
const LABEL = { [REGISTRAR_OF.eth]: 'ENS registrar', [REGISTRAR_OF.base]: 'Basenames registrar', [REGISTRAR_OF.kaia]: 'KNS registrar', [WRAPPER]: 'NameWrapper', [ENS_REG]: 'ENS registry', [BASE_REG]: 'Basenames registry', [KAIA_REG]: 'KNS registry', [RESOLVER]: 'resolver', [UD_POLYGON]: 'UD Polygon', [UD_ETHEREUM]: 'UD Ethereum', [UD_LEGACY]: 'UD legacy' };
const pad = (address) => '0x' + address.replace(/^0x/, '').toLowerCase().padStart(64, '0');
const hashCache = new Map(), nh = (name) => { if (!hashCache.has(name)) hashCache.set(name, tool('node', name)); return hashCache.get(name); };
const labelCache = new Map(), lh = (label) => { if (!labelCache.has(label)) labelCache.set(label, tool('label', label)); return labelCache.get(label); };
const accountCache = new Map(), solAccount = (name) => { if (!accountCache.has(name)) accountCache.set(name, tool('sol-account', name)); return accountCache.get(name); };
const b58Cache = new Map(), b58 = (address) => { if (!b58Cache.has(address)) b58Cache.set(address, Buffer.from(tool('b58-hex', address), 'hex')); return b58Cache.get(address); };
// ENS-style chains: name hash -> { addr (address record), owner (registry owner / registrant), wrapped (registry owner is the NameWrapper) }.
// expiry: label hash (the registered label, right before the root) -> expired? A label not in it was never registered (nameExpires 0 = expired).
// The real registry keeps the records of an expired name until it is registered again, so an expired name still answers resolver -> addr here;
// only the registrar's expiry tells.
const ens = { eth: new Map(), base: new Map(), kaia: new Map() }, expiry = { eth: new Map(), base: new Map(), kaia: new Map() };
const ud = new Map();        // "chain|registry|token id" -> owner (ERC-721 ownerOf); no record = the contract reverts
const sol = new Map();       // name account -> owner (Solana address)

function evmAnswer(m, rq) {
  const call = (rq.params || [])[0] || {}, target = String(call.to || '').toLowerCase(), data = String(call.data || ''), sel = data.slice(2, 10), arg = data.slice(10);
  m.calls.add((LABEL[target] || target) + ':' + sel);
  if (m.mode === 'short') return { result: '0x1234' };
  const reg = ENS_REGISTRY_OF[m.chain];
  if (m.mode === 'lie') return { result: pad(reg && target === reg && sel !== SEL_OWNER ? RESOLVER : m.liar) };
  if (reg && target === reg) { const r = ens[m.chain].get(arg); return { result: pad(sel === SEL_OWNER ? (r ? (r.wrapped ? WRAPPER : r.owner) : '0x0') : (r ? RESOLVER : '0x0')) }; }
  if (reg && target === RESOLVER) { const r = ens[m.chain].get(arg); return { result: pad(r?.addr || '0x0') }; }
  if (reg && target === REGISTRAR_OF[m.chain]) { const e = expiry[m.chain].get(arg); return { result: pad((e === undefined ? 0 : e ? 1 : FUTURE).toString(16)) }; }
  if (m.chain === 'eth' && target === WRAPPER) { const r = ens.eth.get(arg); return { result: pad(r?.wrapped ? r.owner : '0x0') }; }
  const o = ud.get(m.chain + '|' + target + '|' + arg);
  if (o) return { result: pad(o) };
  if (m.chain === 'eth' || m.chain === 'polygon') return { error: { code: 3, message: 'execution reverted: ERC721: invalid token ID' } };
  return { result: pad('0x0') };          // anything else (an expiry query, an unknown contract): zero, i.e. "expired in 1970" / "nothing"
}
function solAnswer(m, rq) {
  m.calls.add(String(rq.method));
  if (rq.method !== 'getAccountInfo') return { error: { code: -32601, message: 'method not found' } };
  if (m.mode === 'short') return { result: { context: { slot: 1 }, value: { data: ['AAAA', 'base64'], executable: false, lamports: 1, owner: NAME_PROGRAM, rentEpoch: 0 } } };
  const owner = m.mode === 'lie' ? m.liar : sol.get((rq.params || [])[0]);
  const value = owner ? { data: [Buffer.concat([b58(ROOT_SOL), b58(owner), Buffer.alloc(32)]).toString('base64'), 'base64'], executable: false, lamports: 1, owner: NAME_PROGRAM, rentEpoch: 0 } : null;
  return { result: { context: { slot: 1 }, value } };
}
// modes: ok · down (connection dropped) · hang (never answers) · garbage (not JSON) · noresult (JSON without result) · http500 · short (well-formed JSON, too-short result) · lie
const servers = [];
const makeMock = (chain, port) => {
  const m = { chain, port, mode: 'ok', reads: 0, calls: new Set(), liar: null };
  const reply = (res, code, obj) => { res.writeHead(code, { 'content-type': 'application/json' }); res.end(JSON.stringify(obj)); };
  const server = http.createServer((req, res) => {
    let body = ''; req.on('data', (d) => { body += d; }); req.on('end', () => {
      if (m.mode === 'down') { req.socket.destroy(); return; }
      if (m.mode === 'hang') return;                     // no answer at all: only the node's own timeout can end the wait
      m.reads++;
      if (m.mode === 'garbage') { res.writeHead(200, { 'content-type': 'text/html' }); res.end('<html><body>502 Bad Gateway</body></html>'); return; }
      if (m.mode === 'http500') return reply(res, 500, { jsonrpc: '2.0', id: 1, error: { code: -32000, message: 'internal error' } });
      if (m.mode === 'noresult') return reply(res, 200, { jsonrpc: '2.0', id: 1 });
      let rq; try { rq = JSON.parse(body); } catch { return reply(res, 200, { jsonrpc: '2.0', id: null, error: { code: -32700, message: 'parse error' } }); }
      reply(res, 200, { jsonrpc: '2.0', id: rq.id ?? 1, ...(chain === 'sol' ? solAnswer(m, rq) : evmAnswer(m, rq)) });
    });
  }).listen(port, '127.0.0.1');
  servers.push(server);
  return m;
};
const CHAINS = ['eth', 'polygon', 'base', 'kaia', 'sol'];
const mockSet = (base) => Object.fromEntries(CHAINS.map((c, i) => [c, makeMock(c, base + i)]));
const rpcOpts = (base) => ['--eth-rpc', u(base), '--polygon-rpc', u(base + 1), '--base-rpc', u(base + 2), '--kaia-rpc', u(base + 3), '--sol-rpc', u(base + 4)];
const MA = mockSet(7720), MB = mockSet(7725), ML = mockSet(7730), MR = mockSet(7735);
const [A, B, L, R, N] = [7700, 7701, 7702, 7703, 7704];

// ---------------------------------------------------------------- networks
const NETS = [
  { id: 'ENS (.eth)', key: 'eth', suffix: 'eth', kind: 'ens', chain: 'eth' },
  { id: 'Basenames (.base.eth)', key: 'base', suffix: 'base.eth', kind: 'ens', chain: 'base' },
  { id: 'Kaia (.kaia)', key: 'kaia', suffix: 'kaia', kind: 'ens', chain: 'kaia' },
  { id: 'Unstoppable Domains on Polygon (.polygon)', key: 'udp', suffix: 'polygon', kind: 'ud', chain: 'polygon', registry: UD_POLYGON },
  { id: 'Unstoppable Domains on Ethereum (.x)', key: 'ude', suffix: 'x', kind: 'ud', chain: 'eth', registry: UD_ETHEREUM },
  { id: 'Solana Name Service (.sol)', key: 'sol', suffix: 'sol', kind: 'sol', chain: 'sol' },
];
const NET = Object.fromEntries(NETS.map((n) => [n.key, n]));
const nameOf = (net, label) => label + '.' + net.suffix;
const chainName = (net, name) => (net.chain === 'kaia' ? name.replace(/\.kaia$/i, '.klay') : name);       // a .kaia name lives under the .klay root on chain
const own = (net, name, addr, extra = {}) => {
  if (net.kind === 'ens') {
    const cn = chainName(net, name), h = nh(cn), parts = cn.split('.'), label = parts[parts.length - 1 - ROOT_LABELS[net.chain]];
    if (addr) { ens[net.chain].set(h, { addr, owner: extra.registrant || addr, wrapped: !!extra.wrapped }); expiry[net.chain].set(lh(label), !!extra.expired); }      // (re)registered: not expired unless said
    else ens[net.chain].delete(h);
  }
  else if (net.kind === 'ud') { const k = net.chain + '|' + net.registry + '|' + nh(name); addr ? ud.set(k, addr) : ud.delete(k); }
  else { const a = solAccount(name); addr ? sol.set(a, addr) : sol.delete(a); }
};
const genKey = (net) => tool(net.kind === 'sol' ? 'gen-sol' : 'gen').split(' ');                       // [secret, address] of the network's own key type
const sign = (net, secret, name, jj, time) => JSON.parse(tool(net.kind === 'sol' ? 'sign-sol' : 'sign', secret, name, jj, String(time)));
const bindOn = async (port, name) => get(u(port) + '/bind/' + encodeURIComponent(name));
const balanceOn = async (port, hex) => (await get(u(port) + '/status'))?.bakiye?.[hex] ?? 0;
const seqOf = async (hex) => (await get(u(B) + '/seq/' + hex))?.sira;

try {
  // ---------------------------------------------------------------- set-up: wallets, nodes, money
  const W = {};
  const makeWallet = async (name) => { await cli(name, u(A), 'create'); const jj = (await cli(name, u(A), 'address')).out.trim().split(/\s+/).find((x) => x.startsWith('jj1')); let hex = ''; try { hex = readAddress(jj); } catch {} W[name] = { ks: name, jj, hex }; };
  await Promise.all(['bob', 'carol', 'mallory', ...NETS.map((n) => 'rcp-' + n.key)].map(makeWallet));
  const bob = W.bob, carol = W.carol, mallory = W.mallory, rcp = (net) => W['rcp-' + net.key];
  check('wallets created (sender bob, one recipient per network, carol, mallory)', Object.values(W).every((w) => /^[0-9a-f]{88}$/.test(w.hex)), JSON.stringify(Object.values(W).map((w) => w.jj)));
  start(A, [...rpcOpts(7720), '--bind-renew', '2', '--block-time', '1', '--reward', bob.hex]); await ready(A);
  start(B, ['--peers', u(A), ...await joinArgs(u(A)), ...rpcOpts(7725), '--bind-renew', '2', '--mine', '0']); await ready(B);
  for (const w of [carol, mallory, ...NETS.map(rcp)]) await cli(w.ks, u(A), 'msg-read');       // every recipient announces its mailbox on the network
  const boxes = await until(async () => (await Promise.all([carol, mallory, ...NETS.map(rcp)].map((w) => get(u(B) + '/mailbox-of/' + w.hex)))).every(Boolean), 30000);
  const funded = await until(async () => (await balanceOn(B, bob.hex)) >= 15 * UNIT, 120000);
  check('the two nodes run with all five read endpoints; recipients\' mailboxes and the sender\'s mined JJ reached the sender\'s node', (await get(u(A) + '/status'))?.kopru === true && (await get(u(B) + '/status'))?.kopru === true && boxes >= 0 && funded >= 0, `mailboxes ${boxes}, funds ${funded}`);

  // ---------------------------------------------------------------- the full path, network by network
  const AMOUNTS = { eth: '1.25', base: '2.5', kaia: '0.75', udp: '3', ude: '1.5', sol: '0.5' };
  const keys = {};
  for (const net of NETS) {
    console.log(net.id);
    const [s1, o1] = genKey(net), [s2, o2] = genKey(net), [sx, ox] = genKey(net);       // first owner, next owner, attacker
    keys[net.key] = { s1, o1, s2, o2, sx, ox };
    const r = rcp(net), name = nameOf(net, 'pay-' + net.key), other = nameOf(net, 'other-' + net.key), nobody = nameOf(net, 'nobody-' + net.key);
    own(net, name, o1); own(net, other, o1);
    const t1 = Date.now();
    const b1 = await post(u(A) + '/bind', { bag: sign(net, s1, name, r.jj, t1) });
    const spread = await until(async () => (await bindOn(B, name))?.adres === r.hex, 20000);
    check(`${name}: the owner's signed binding was accepted and reached the sender's node`, b1?.tamam === true && spread >= 0, JSON.stringify(b1));

    const m1 = await cli(bob.ks, u(B), 'msg-send', name, `message to ${name}`);
    const r1 = await readUntil(r.ks, u(A), 'msg-read', new RegExp('message to ' + esc(name)));
    check(`${name}: jjnet msg-send <name> from the other node arrived in the bound JJ wallet`, m1.code === 0 && /message sent/.test(m1.out) && r1.ok, (m1.out + ' | ' + r1.out).slice(-240));
    const m2 = await cli(bob.ks, u(B), 'mail-send', name, `subject for ${name}`, `mail body for ${name}`);
    const r2 = await readUntil(r.ks, u(A), 'mail-read', new RegExp('mail body for ' + esc(name)));
    check(`${name}: jjnet mail-send <name> arrived in the bound JJ wallet's mailbox`, m2.code === 0 && /mail delivered/.test(m2.out) && r2.ok && new RegExp('subject for ' + esc(name)).test(r2.out), (m2.out + ' | ' + r2.out).slice(-240));
    const want = Math.round(Number(AMOUNTS[net.key]) * UNIT);
    const m3 = await cli(bob.ks, u(B), 'send', name, AMOUNTS[net.key]);
    const paid = await until(async () => (await balanceOn(A, r.hex)) === want, 60000);
    check(`${name}: jjnet send <name> ${AMOUNTS[net.key]} credited exactly ${AMOUNTS[net.key]} JJ to the bound JJ address on the chain`, m3.code === 0 && paid >= 0, m3.out.slice(-200) + ' balance ' + (await balanceOn(A, r.hex)));

    // unbound name: nothing is sent, nothing is signed
    const seq0 = await seqOf(bob.hex);
    const n1 = await cli(bob.ks, u(B), 'msg-send', nobody, 'must not arrive (unbound)'), n2 = await cli(bob.ks, u(B), 'mail-send', nobody, 'x', 'must not arrive (unbound)'), n3 = await cli(bob.ks, u(B), 'send', nobody, '1');
    check(`${name}: msg-send, mail-send and send to an unbound name (${nobody}) are refused with the reason; no transaction was made`, [n1, n2, n3].every((x) => x.code !== 0 && /not bound to JJ/.test(x.out)) && (await seqOf(bob.hex)) === seq0, [n1, n2, n3].map((x) => x.out.trim().slice(-80)).join(' | '));
    // an older record of the same owner replayed: the name does not move
    const old = await post(u(A) + '/bind', { bag: sign(net, s1, name, carol.jj, t1 - 60000) });
    check(`${name}: an older record (earlier time, other JJ address) replayed does not move the name`, (await bindOn(A, name))?.adres === r.hex && (await bindOn(B, name))?.adres === r.hex, JSON.stringify(old));
    // a signature made for one name, put on another name of the same owner
    const reused = { ...sign(net, s1, name, carol.jj, Date.now()), isim: other };
    const ru = await post(u(A) + '/bind', { bag: reused });
    check(`${name}: its signature moved onto ${other} (same owner) is refused (${ru?.hata})`, ['not-owner', 'sig'].includes(ru?.hata) && (await bindOn(A, other)) === null, JSON.stringify(ru));
    // a signature of the wrong network type (Solana on an Ethereum-style name, Ethereum on a .sol name)
    let wrong;
    if (net.kind === 'sol') { const [es] = tool('gen').split(' '); wrong = { ...JSON.parse(tool('sign', es, name, carol.jj, String(Date.now()))), imzalayan: o1 }; }
    else { const [ss] = tool('gen-sol').split(' '); wrong = JSON.parse(tool('sign-sol', ss, name, carol.jj, String(Date.now()))); }
    const wr = await post(u(A) + '/bind', { bag: wrong });
    check(`${name}: a ${net.kind === 'sol' ? 'Ethereum (secp256k1)' : 'Solana (ed25519)'} signature is refused (sig) and the binding is unchanged`, wr?.hata === 'sig' && (await bindOn(A, name))?.adres === r.hex, JSON.stringify(wr));
    // upper case: cannot be bound as a separate name, even if someone holds that unnormalised spelling on chain; the wallet lowercases (as ENS clients do)
    const upper = name.toUpperCase();
    own(net, upper, ox);
    const up = await post(u(A) + '/bind', { bag: sign(net, sx, upper, mallory.jj, Date.now()) });
    const m4 = await cli(bob.ks, u(B), 'msg-send', upper, `upper case to ${name}`);
    check(`${name}: "${upper}" cannot be bound even by the holder of that unnormalised spelling (name); the node does not resolve it; the wallet lowercases it (ENS-style normalisation) and sends`, up?.hata === 'name' && (await bindOn(B, upper)) === null && m4.code === 0, JSON.stringify(up) + ' ' + m4.out.slice(-120));
    // Unicode homograph: Cyrillic "а" (U+0430) in place of Latin "a"
    const homograph = name.replace('a', 'а');
    own(net, homograph, ox);
    const hg = await post(u(A) + '/bind', { bag: sign(net, sx, homograph, mallory.jj, Date.now()) });
    const m5 = await cli(bob.ks, u(B), 'msg-send', homograph, 'must not arrive (homograph)');
    check(`${name}: the homograph "${homograph}" (Cyrillic a) cannot be bound, does not resolve, and a message to it is refused`, hg?.hata === 'name' && (await bindOn(B, homograph)) === null && m5.code !== 0 && !/message sent/.test(m5.out), JSON.stringify(hg) + ' ' + m5.out.slice(-120));
    const rr = await readUntil(r.ks, u(A), 'msg-read', new RegExp('upper case to ' + esc(name)));
    check(`${name}: the recipient got the upper-case message and none of the refused ones`, rr.ok && !/must not arrive/.test(rr.out), rr.out.slice(-240));
    const mr = await cli(mallory.ks, u(A), 'msg-read');
    check(`${name}: the attacker's wallet (holder of the upper-case and homograph spellings) received nothing`, !new RegExp(esc(name) + '|must not arrive', 'i').test(mr.out), mr.out.slice(-160));

    // the name changes hands on its network: after the re-check the binding drops, sends are refused, nothing more reaches the old owner
    own(net, name, o2);
    const dropped = await until(async () => (await bindOn(A, name)) === null && (await bindOn(B, name)) === null, 25000);
    check(`${name}: the name changed hands; at the next re-check both nodes dropped the binding (${(dropped / 1000).toFixed(1)} s)`, dropped >= 0);
    const seq1 = await seqOf(bob.hex), bal1 = await balanceOn(A, r.hex);
    const d1 = await cli(bob.ks, u(B), 'msg-send', name, 'must not arrive (after transfer)'), d2 = await cli(bob.ks, u(B), 'send', name, '1');
    await sleep(3000);
    check(`${name}: after the drop msg-send and send to the name are refused; no transaction, the old owner's balance is unchanged`, d1.code !== 0 && /not bound to JJ/.test(d1.out) && d2.code !== 0 && /not bound to JJ/.test(d2.out) && (await seqOf(bob.hex)) === seq1 && (await balanceOn(A, r.hex)) === bal1, (d1.out + ' | ' + d2.out).slice(-200));
    const nb = await post(u(A) + '/bind', { bag: sign(net, s2, name, carol.jj, Date.now()) });
    await until(async () => (await bindOn(B, name))?.adres === carol.hex, 20000);
    const m6 = await cli(bob.ks, u(B), 'msg-send', name, `for the new owner of ${name}`);
    const rc = await readUntil(carol.ks, u(A), 'msg-read', new RegExp('for the new owner of ' + esc(name)));
    const ro = await cli(r.ks, u(A), 'msg-read');
    check(`${name}: the new owner bound it to another JJ wallet; the next message went there and not to the old owner`, nb?.tamam === true && m6.code === 0 && rc.ok && !/for the new owner of|must not arrive/.test(ro.out), (JSON.stringify(nb) + ' ' + rc.out + ' | ' + ro.out).slice(-260));
  }

  // ---------------------------------------------------------------- ENS-style names: registrant transfer without an address change, and expiry
  console.log('ENS-style names (.eth, .base.eth, .kaia): transfer of the registry owner, expiry');
  for (const net of [NET.eth, NET.base, NET.kaia]) {
    const { s1, o1, o2 } = keys[net.key], r = rcp(net), name = nameOf(net, 'xfer-' + net.key);
    own(net, name, o1);
    const b = await post(u(A) + '/bind', { bag: sign(net, s1, name, r.jj, Date.now()) });
    const bs = await until(async () => (await bindOn(B, name))?.adres === r.hex, 20000);
    check(`${name}: bound by the holder of its address record`, b?.tamam === true && bs >= 0, JSON.stringify(b));
    own(net, name, o1, { registrant: o2 });                 // the name (registry owner) moved to o2; its address record still says o1
    const xd = await until(async () => (await bindOn(A, name)) === null && (await bindOn(B, name)) === null, 20000);
    const xs = await cli(bob.ks, u(B), 'msg-send', name, 'must not arrive (registrant changed)');
    check(`${name}: transferred to a new registry owner with the address record unchanged; at the re-check both nodes dropped the binding and a send is refused (${(xd / 1000).toFixed(1)} s)`, b?.tamam === true && xd >= 0 && xs.code !== 0 && /not bound to JJ/.test(xs.out), xs.out.slice(-120));
    check(`${name}: the holder of the address record alone cannot bind it again (not-owner)`, (await post(u(A) + '/bind', { bag: sign(net, s1, name, r.jj, Date.now()) }))?.hata === 'not-owner');
    const ename = nameOf(net, 'expired-' + net.key);
    own(net, ename, o1, { expired: true });
    const e = await post(u(A) + '/bind', { bag: sign(net, s1, ename, r.jj, Date.now()) });
    check(`${ename}: a name past its expiry (records still on chain, as the registry keeps them) is not bound (expired)`, e?.hata === 'expired' && (await bindOn(A, ename)) === null, JSON.stringify(e));
    const lname = nameOf(net, 'lapse-' + net.key);
    own(net, lname, o1);
    const lb = await post(u(A) + '/bind', { bag: sign(net, s1, lname, r.jj, Date.now()) });
    own(net, lname, o1, { expired: true });                  // the registration runs out while bound
    const ld = await until(async () => (await bindOn(A, lname)) === null && (await bindOn(B, lname)) === null, 20000);
    check(`${lname}: a bound name whose registration expires is dropped at the next re-check on both nodes (${(ld / 1000).toFixed(1)} s)`, lb?.tamam === true && ld >= 0, JSON.stringify(lb));
  }
  {
    // ENS NameWrapper: a wrapped name's registry owner is the NameWrapper; the holder is the wrapper's ownerOf(node)
    const { s1, o1, o2 } = keys.eth, r = rcp(NET.eth), wname = nameOf(NET.eth, 'wrapped-eth'), wother = nameOf(NET.eth, 'wrapped-other-eth');
    own(NET.eth, wname, o1, { wrapped: true });
    const wb = await post(u(A) + '/bind', { bag: sign(NET.eth, s1, wname, r.jj, Date.now()) });
    check(`${wname}: a wrapped .eth name (registry owner = NameWrapper) is bound by the NameWrapper's owner`, wb?.tamam === true && (await bindOn(A, wname))?.adres === r.hex, JSON.stringify(wb));
    own(NET.eth, wother, o2, { wrapped: true }); ens.eth.get(nh(wother)).addr = o1;          // address record o1, wrapped and held by o2
    const wo = await post(u(A) + '/bind', { bag: sign(NET.eth, s1, wother, r.jj, Date.now()) });
    check(`${wother}: a wrapped name held by someone else is not bound by the address record holder (not-owner)`, wo?.hata === 'not-owner', JSON.stringify(wo));
  }
  note('calls node A made to the mock Ethereum: ' + [...MA.eth.calls].sort().join(', '));
  note('expiry is not applicable to Unstoppable Domains (no renewal) and to .sol names (SNS names do not expire)');
  check('node A asked the registry owner, the registrar expiry and the NameWrapper on Ethereum', ['ENS registry:' + SEL_OWNER, 'ENS registrar:d6e4fa86', 'NameWrapper:6352211e'].every((c) => MA.eth.calls.has(c)), [...MA.eth.calls].join(', '));

  // ---------------------------------------------------------------- replay after an unbind (no tombstone)
  console.log('replay of an older record after the binding was dropped');
  const replayOld = {};
  for (const net of NETS) {
    const { s1, o1, o2 } = keys[net.key], r = rcp(net), name = nameOf(net, 'replay-' + net.key);
    own(net, name, o1);
    const t = Date.now(), older = sign(net, s1, name, r.jj, t);
    replayOld[net.key] = older;
    await post(u(A) + '/bind', { bag: older });
    await post(u(A) + '/bind', { bag: sign(net, s1, name, carol.jj, t + 1000) });       // the owner's latest choice: carol
    await until(async () => (await bindOn(B, name))?.adres === carol.hex, 20000);
    own(net, name, o2);
    const gone = await until(async () => (await bindOn(A, name)) === null && (await bindOn(B, name)) === null, 25000);
    const r0 = await post(u(A) + '/bind', { bag: older });
    check(`${name}: while the name belongs to someone else, the previous owner's records are refused`, gone >= 0 && r0?.hata === 'not-owner', JSON.stringify(r0));
    own(net, name, o1);                                      // the name comes back to the first owner (bought back, or the address record pointed back)
    const r1 = await post(u(A) + '/bind', { bag: older });
    const now = await bindOn(A, name);
    // A saw the drop, so it keeps a (local) tombstone: the replay is refused with "tombstone" and the name stays unbound
    check(`${name}: after the unbind, replaying the owner's OLDER record (superseded by a newer one) on a node that saw the removal is refused (tombstone)`, r1?.hata === 'tombstone' && now === null && (await bindOn(B, name)) === null,
      `${JSON.stringify(r1)} (now bound to ${now?.adres === r.hex ? 'the OLD address' : now?.adres === carol.hex ? 'the latest address' : 'nothing'})`);
  }
  // a SIGNED tombstone (by the name's current owner) is shared: the removal spreads, and a node joining later receives it (checked on node N below)
  const tombName = nameOf(NET.eth, 'tomb-eth'), tombOld = sign(NET.eth, keys.eth.s1, tombName, carol.jj, Date.now());
  own(NET.eth, tombName, keys.eth.o1);
  await post(u(A) + '/bind', { bag: tombOld });
  await until(async () => (await bindOn(B, tombName))?.adres === carol.hex, 20000);
  const tombRec = JSON.parse(tool('unsign', keys.eth.s1, tombName, String(Date.now() + 1000)));
  const ut = await post(u(A) + '/unbind', { bag_sil: tombRec });
  const tg = await until(async () => (await bindOn(A, tombName)) === null && (await bindOn(B, tombName)) === null && ((await get(u(B) + '/bind-tombs')) || []).some((x) => x.isim === tombName), 20000);
  const tr = await post(u(B) + '/bind', { bag: tombOld });
  check(`${tombName}: the current owner signed a tombstone; both nodes removed the binding, the tombstone spread, and the old record replayed is refused (tombstone) (${(tg / 1000).toFixed(1)} s)`, ut?.tamam === true && tg >= 0 && tr?.hata === 'tombstone', JSON.stringify(ut) + ' ' + JSON.stringify(tr));
  const ft = await post(u(A) + '/unbind', { bag_sil: JSON.parse(tool('unsign', keys.eth.sx, nameOf(NET.eth, 'pay-eth'), String(Date.now()))) });
  check('a forged tombstone (signed by a key that does not hold the name) is refused (not-owner) and the binding stays', ft?.hata === 'not-owner' && (await bindOn(A, nameOf(NET.eth, 'pay-eth')))?.adres === carol.hex, JSON.stringify(ft));

  // ---------------------------------------------------------------- RPC lies (node L trusts a lying endpoint)
  console.log('an RPC that lies about the owner');
  {
    const [xe, xeAddr] = tool('gen').split(' '), [xs, xsAddr] = tool('gen-sol').split(' ');
    for (const c of ['eth', 'polygon', 'base', 'kaia']) { ML[c].mode = 'lie'; ML[c].liar = xeAddr; }
    ML.sol.mode = 'lie'; ML.sol.liar = xsAddr;
    start(L, ['--peers', u(A), ...await joinArgs(u(A)), ...rpcOpts(7730), '--bind-renew', '2', '--mine', '0']); await ready(L);
    for (const net of [NET.eth, NET.sol]) {
      const name = nameOf(net, 'pay-' + net.key);
      const x = await post(u(L) + '/bind', { bag: sign(net, net.kind === 'sol' ? xs : xe, name, mallory.jj, Date.now()) });
      // ACCEPTED TRUST (not a defect): with a single endpoint per network the node trusts it alone and says so at startup (WARNING ... single endpoint).
      // Several endpoints are the remedy (majority, checked below); the other nodes re-verify themselves, so the lie stays on this node.
      check(`${name}: a node whose ONLY endpoint lies trusts it (documented single-endpoint trust; the node warns at startup)`, x?.tamam === true, JSON.stringify(x));
      await sleep(6000);                                     // broadcast and two polling rounds
      check(`${name}: the lying node's binding does not spread: nodes with an honest RPC re-verify it and keep the real one (carol)`, (await bindOn(A, name))?.adres === carol.hex && (await bindOn(B, name))?.adres === carol.hex, JSON.stringify(await bindOn(A, name)));
      const m = await cli(bob.ks, u(B), 'msg-send', name, `after the lie ${name}`);
      const rc = await readUntil(carol.ks, u(A), 'msg-read', new RegExp('after the lie ' + esc(name)));
      check(`${name}: a message sent through an honest node still reaches the real owner's wallet`, m.code === 0 && rc.ok, (m.out + rc.out).slice(-200));
    }
    procs.get(L).kill(); await sleep(1500);
    // the same lying endpoint as one of three (the other two honest): the majority decides, the attacker's record is refused
    const triple = (c) => [ML[c].port, MA[c].port, MB[c].port].map(u).join(',');
    start(L, ['--peers', u(A), ...await joinArgs(u(A)), '--eth-rpc', triple('eth'), '--polygon-rpc', triple('polygon'), '--base-rpc', triple('base'), '--kaia-rpc', triple('kaia'), '--sol-rpc', triple('sol'), '--bind-renew', '2', '--mine', '0'], 'v' + L + '-majority'); await ready(L);
    for (const net of [NET.eth, NET.sol]) {
      const name = nameOf(net, 'pay-' + net.key);
      const x = await post(u(L) + '/bind', { bag: sign(net, net.kind === 'sol' ? xs : xe, name, mallory.jj, Date.now()) });
      const got = await until(async () => (await bindOn(L, name))?.adres === carol.hex, 20000);
      check(`${name}: with three endpoints (one lying, two honest) the attacker's record is refused (not-owner) and the node takes the real binding from its peer (${(got / 1000).toFixed(1)} s)`, x?.hata === 'not-owner' && got >= 0, JSON.stringify(x));
    }
    procs.get(L).kill();
  }

  // ---------------------------------------------------------------- RPC hangs (no answer at all)
  console.log('an RPC that does not answer');
  for (const net of [NET.eth, NET.sol]) {
    const { s1, o1 } = keys[net.key], name = nameOf(net, 'hang-' + net.key), bound = nameOf(net, 'pay-' + net.key);
    own(net, name, o1);
    MA[net.chain].mode = 'hang';
    const t = Date.now(), pending = post(u(A) + '/bind', { bag: sign(net, s1, name, carol.jj, Date.now()) }, 40000);
    await sleep(1500);
    const tipT = Date.now(), tip = await get(u(A) + '/tip'), tipMs = Date.now() - tipT;
    const res = await pending, took = Date.now() - t;
    check(`${name}: the node stays responsive while its RPC hangs (/tip answered in ${tipMs} ms during the pending /bind)`, !!tip && tipMs < 3000);
    check(`${name}: a /bind while the RPC hangs ends with "unreadable" after the node's own timeout (${(took / 1000).toFixed(1)} s); nothing is bound`, res?.hata === 'unreadable' && (await bindOn(A, name)) === null, JSON.stringify(res));
    await sleep(4000);
    check(`${name}: while the RPC hangs, the verified binding of ${bound} is kept (the name did not change hands) and still points to its owner`, (await bindOn(A, bound))?.adres === carol.hex);
    MA[net.chain].mode = 'ok';
  }
  await sleep(10000);                                        // let the re-check thread finish the reads that were still waiting on the hung endpoint
  await until(async () => (await Promise.all([NET.eth, NET.udp, NET.sol].map((net) => get(u(A) + '/bind/' + nameOf(net, 'pay-' + net.key))))).every((x) => x?.durum === 'dogrulandi'), 30000);

  // ---------------------------------------------------------------- malformed RPC replies
  console.log('malformed RPC replies');
  const watched = [NET.eth, NET.udp, NET.sol];
  for (const mode of ['garbage', 'noresult', 'http500', 'short']) {
    for (const c of ['eth', 'polygon', 'sol']) MA[c].mode = mode;
    const errors = [];
    for (const net of watched) {
      const { s1, o1 } = keys[net.key], name = nameOf(net, `mal-${mode}-${net.key}`);
      own(net, name, o1);
      const x = await post(u(A) + '/bind', { bag: sign(net, s1, name, carol.jj, Date.now()) });
      errors.push((x?.hata || JSON.stringify(x)) + ((await bindOn(A, name)) === null ? '' : ' (BOUND)'));
    }
    // stricter than before (#31): every malformed reply is "unreadable", never "no such name" (was: unreadable or no-name; "short" gave no-name)
    check(`RPC replies "${mode}": new bindings are refused as unreadable on all three networks, never as "no such name" (${errors.join(', ')})`, errors.every((e) => e === 'unreadable'));
    await sleep(5000);                                       // re-check rounds with the malformed endpoint (fewer than --bind-fail-limit 6)
    const after = await Promise.all(watched.map((net) => raw(u(A) + '/bind/' + nameOf(net, 'pay-' + net.key))));
    check(`RPC replies "${mode}": existing bindings are kept (the record is never deleted) and never point anywhere else`, after.every((x) => x.body?.isim && (x.body.adres === carol.hex || x.body.adres === undefined)), JSON.stringify(after.map((x) => x.body?.durum)));
    check(`RPC replies "${mode}": treated as unreadable, the re-check kept all three bindings resolving (shown as unverified)`, after.every((x) => x.code === 200 && x.body?.adres === carol.hex && x.body?.durum === 'dogrulanamiyor'), JSON.stringify(after.map((x) => [x.code, x.body?.durum])));
    for (const c of ['eth', 'polygon', 'sol']) MA[c].mode = 'ok';
    // a successful read resets the failure count; wait for it so the next mode starts from zero (failures in a row would add up across modes)
    const back = await until(async () => (await Promise.all(watched.map((net) => get(u(A) + '/bind/' + nameOf(net, 'pay-' + net.key))))).every((x) => x?.durum === 'dogrulandi'), 20000);
    check(`RPC replies "${mode}": once the endpoint answered properly again the three bindings were verified again (${(back / 1000).toFixed(1)} s)`, back >= 0);
  }

  // ---------------------------------------------------------------- outage while the name changes hands
  console.log('outage while the name changes hands');
  {
    const net = NET.eth, { s1, o1, o2 } = keys.eth, r = rcp(net), name = nameOf(net, 'stale-eth');
    own(net, name, o1);
    await post(u(A) + '/bind', { bag: sign(net, s1, name, r.jj, Date.now()) });
    await until(async () => (await bindOn(B, name))?.adres === r.hex, 20000);
    MA.eth.mode = 'down'; MB.eth.mode = 'down';
    own(net, name, o2);
    // the outage lasts until --bind-fail-limit (6) re-checks in a row have failed (--bind-renew 2: about 12 s); then the binding is suspended
    const sp = await until(async () => (await raw(u(A) + '/bind/' + name)).body?.durum === 'askida' && (await raw(u(B) + '/bind/' + name)).body?.durum === 'askida', 40000);
    const sr = await raw(u(B) + '/bind/' + name);
    const m = await cli(bob.ks, u(B), 'msg-send', name, 'sent during the outage');
    check(`${name}: changed hands during an RPC outage; after 6 failed re-checks the binding is suspended on both nodes (503 without the address, record kept) and a message sent meanwhile is refused (${(sp / 1000).toFixed(1)} s)`, sp >= 0 && sr.code === 503 && sr.body?.adres === undefined && m.code !== 0 && /suspended/.test(m.out) && !/message sent/.test(m.out), m.out.trim().slice(-140));
    note('until the suspension (6 re-check intervals; about an hour with the default 600 s) the name still resolves to the previous holder: the accepted window');
    MA.eth.mode = 'ok'; MB.eth.mode = 'ok';
    const ds = await until(async () => (await bindOn(A, name)) === null && (await bindOn(B, name)) === null, 25000);
    check(`${name}: once the RPC is readable again, the next re-check drops it on both nodes (${(ds / 1000).toFixed(1)} s)`, ds >= 0);
    const rv = await until(async () => (await Promise.all([A, B].map((p) => get(u(p) + '/bind/' + nameOf(NET.eth, 'pay-eth'))))).every((x) => x?.durum === 'dogrulandi'), 20000);
    check(`the other Ethereum bindings, suspended during the outage, were verified again and resolve on both nodes (${(rv / 1000).toFixed(1)} s)`, rv >= 0);
  }

  // ---------------------------------------------------------------- re-check ("cache") period
  console.log('re-check period (--bind-renew)');
  {
    const net = NET.eth, { s1, o1, o2 } = keys.eth, name = nameOf(net, 'cache-eth'), PERIOD = 10;
    start(R, [...rpcOpts(7735), '--bind-renew', String(PERIOD), '--mine', '0']); await ready(R);
    own(net, name, o1);
    const b = await post(u(R) + '/bind', { bag: sign(net, s1, name, carol.jj, Date.now()) });
    const r0 = MR.eth.reads;
    for (let i = 0; i < 30; i++) await bindOn(R, name);
    const lookups = MR.eth.reads - r0;
    check(`a lookup is served from the node's bindings, not from the RPC (30 lookups -> ${lookups} RPC reads)`, b?.tamam === true && lookups < 10);
    const r1 = MR.eth.reads; await sleep((PERIOD + 2) * 1000);
    check(`the bound name is re-read from the RPC once per period (${MR.eth.reads - r1} reads in ${PERIOD + 2} s)`, MR.eth.reads - r1 >= 2);
    own(net, name, o2);
    const t = Date.now(); let lastSeen = 0;
    const gone = await until(async () => { const x = await bindOn(R, name); if (x) lastSeen = Date.now() - t; return x === null; }, (PERIOD + 6) * 1000);
    check(`after the owner changed, the binding dropped within one period (--bind-renew ${PERIOD}: dropped after ${(gone / 1000).toFixed(1)} s)`, gone >= 0 && gone <= (PERIOD + 4) * 1000);
    note(`until then the name still resolved to the old owner (last seen ${(lastSeen / 1000).toFixed(1)} s after the transfer); the default period is 600 s (node.rs, "bind-renew")`);
  }

  // ---------------------------------------------------------------- a node joining later pulls the bindings by polling (F161)
  console.log('a node joining later');
  {
    start(N, ['--peers', u(B), ...await joinArgs(u(B)), ...rpcOpts(7725), '--bind-renew', '2', '--mine', '0']); await ready(N);
    await until(async () => !!(await get(u(N) + '/mailbox-of/' + carol.hex)), 30000);        // mailboxes also arrive by polling
    const names = NETS.map((net) => nameOf(net, 'pay-' + net.key));
    const got = await until(async () => (await Promise.all(names.map((n) => bindOn(N, n)))).every((x) => x?.adres === carol.hex), 30000);
    check(`a node started later took all six bindings from its peer by polling /binds and verified each itself (${(got / 1000).toFixed(1)} s)`, got >= 0);
    // shared tombstone: N got it from its peer, so the deleted binding's old signature is refused there too
    const nt = await until(async () => ((await get(u(N) + '/bind-tombs')) || []).some((x) => x.isim === tombName), 20000);
    const nr = await post(u(N) + '/bind', { bag: tombOld });
    check(`${tombName}: the node joining later received the signed tombstone from its peer and refuses the old record (tombstone)`, nt >= 0 && nr?.hata === 'tombstone' && (await bindOn(N, tombName)) === null, JSON.stringify(nr));
    // a LOCAL drop (re-check found another owner) is not shared: N has no tombstone for replay-eth.eth, the record is genuine and its signer holds the
    // name again, so N accepts it after verifying it on the network. This is the designed behaviour (PR #31: automatic drops stay local, every node
    // verifies itself); only a tombstone signed by the owner (above) stops such a replay network-wide. The nodes that saw the drop still refuse it.
    const rn = nameOf(NET.eth, 'replay-eth'), na = await post(u(N) + '/bind', { bag: replayOld.eth });
    check(`${rn}: on the late node (no tombstone) the older but genuine record of the current owner is accepted after verification; node A (which saw the drop) still refuses it`, na?.tamam === true && (await bindOn(N, rn))?.adres === rcp(NET.eth).hex && (await post(u(A) + '/bind', { bag: replayOld.eth }))?.hata === 'tombstone', JSON.stringify(na));
    const m = await cli(bob.ks, u(N), 'msg-send', names[5], 'via the late node');
    const rc = await readUntil(carol.ks, u(A), 'msg-read', /via the late node/);
    check('a message to a .sol name sent through the late node reached the bound wallet', m.code === 0 && rc.ok, (m.out + rc.out).slice(-200));
  }

  // ---------------------------------------------------------------- the /bridge page
  console.log('/bridge page');
  {
    const page = await fetch(u(A) + '/bridge').then(async (r) => ({ code: r.status, text: await r.text() })).catch(() => ({ code: 0, text: '' }));
    const listed = ['.eth', '.base.eth', '.kaia', '.polygon', '.sol', 'Unstoppable Domains'].filter((x) => page.text.includes(x));
    check(`GET /bridge loads and lists the networks (${listed.join(' ')})`, page.code === 200 && listed.length === 6 && /personal_sign/.test(page.text) && /signMessage/.test(page.text) && /JJ baglama\\nisim: /.test(page.text) && /fetch\('\/bind'/.test(page.text), `code ${page.code}`);
  }

  console.log(`         (mock reads: A ${CHAINS.map((c) => c + ' ' + MA[c].reads).join(', ')}; B ${CHAINS.map((c) => c + ' ' + MB[c].reads).join(', ')})`);

  // ---------------------------------------------------------------- optional: real networks (read only, no binding can succeed)
  if (LIVE) {
    console.log('real networks (--live, read only)');
    const P = 7705;
    start(P, ['--eth-rpc', 'https://ethereum-rpc.publicnode.com', '--sol-rpc', 'https://solana-rpc.publicnode.com', '--polygon-rpc', 'https://polygon-bor-rpc.publicnode.com', '--mine', '0']); await ready(P);
    const [fe] = tool('gen').split(' '), [fs] = tool('gen-sol').split(' ');
    const v = await post(u(P) + '/bind', { bag: sign(NET.eth, fe, 'vitalik.eth', mallory.jj, Date.now()) }, 40000);
    check('real Ethereum: a forged binding for vitalik.eth (random key) is refused as not-owner', v?.hata === 'not-owner', JSON.stringify(v));
    const s = await post(u(P) + '/bind', { bag: sign(NET.sol, fs, 'bonfida.sol', mallory.jj, Date.now()) }, 40000);
    check('real Solana: a forged binding for bonfida.sol (random key) is refused as not-owner', s?.hata === 'not-owner', JSON.stringify(s));
    const n = await post(u(P) + '/bind', { bag: sign(NET.eth, fe, 'jj-net-no-such-name-2026.eth', mallory.jj, Date.now()) }, 40000);
    check('real Ethereum: a name that does not exist is refused as no-name', n?.hata === 'no-name', JSON.stringify(n));
  }
} finally {
  for (const s of procs.values()) s.kill();
  for (const s of servers) { s.close(); s.closeAllConnections?.(); }
  await sleep(600);
  try { rmSync(tmp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${passed} ok, ${failed} failed`);
if (known) console.log(`(${known} known defect${known === 1 ? '' : 's'} reported above, not counted as failures)`);
process.exit(failed ? 1 : 0);

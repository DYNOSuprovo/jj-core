// Compact prober records (rules key proberRecordHeight) on two real nodes (ports 8220, 8221) with the real prober, which runs across the
// height H without being started again. It reaches the second node through a small proxy (port 8225) that answers some rounds wrongly, in a pattern
// of its own. So the results that must stand in the chain for that node are known: every round once and in order. Only at H those may be missing
// that the prober says it has given up.
// A temporary folder; never touches a live network. Usage: node tests/e2e/prober-record-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { createServer, request } from 'node:http';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { probeTx, wallet } from './lib/protocol.mjs';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const bin = (name) => join(ROOT, 'target', 'release', name + (process.platform === 'win32' ? '.exe' : ''));
const NODE = bin('node'), JJNET = bin('jjnet'), H = 60, A = 8220, B = 8221, PROXY = 8225;
const temp = mkdtempSync(join(tmpdir(), 'jj-prober-record-')), key = join(temp, 'deneyici.json'), processes = [];
let ok = 0, failed = 0, log = '';
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const u = (port) => 'http://127.0.0.1:' + port;
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(8000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const until = async (condition, s) => { for (let i = 0; i < s * 4; i++) { if (await condition()) return true; await sleep(250); } return false; };
const run = (program, args) => { const p = spawn(program, args, { stdio: ['ignore', 'pipe', 'pipe'] }); for (const s of [p.stdout, p.stderr]) s.on('data', (d) => { log += d; }); processes.push(p); return p; };

// the proxy: one round of the prober asks /status once, leaves an envelope and asks for it back. `expected`: the message result of each round
const expected = [], PATTERN = [true, true, false, true, false, false, true, true, true, false, true];
const proxy = createServer((q, a) => {
  const parts = [];
  q.on('data', (d) => parts.push(d));
  q.on('end', () => {
    if (q.url === '/status') expected.push(false);
    const good = PATTERN[(expected.length - 1) % PATTERN.length];
    if (q.url === '/envelope' && !good) { a.writeHead(500); a.end('{}'); return; }
    const out = request({ host: '127.0.0.1', port: B, path: q.url, method: q.method, headers: q.headers }, (r) => {
      if (q.method === 'GET' && q.url.startsWith('/envelope/') && r.statusCode === 200) expected[expected.length - 1] = true;
      a.writeHead(r.statusCode, r.headers);
      r.pipe(a);
    });
    out.on('error', () => { a.writeHead(502); a.end(); });
    out.end(Buffer.concat(parts));
  });
});

try {
  const address = spawnSync(JJNET, ['prober', '--key', key, '--address'], { encoding: 'utf8' }).stdout.trim();
  const rules = { network: 'prober-record-test', networkSigHeight: 1, timedHeight: 1, blockTime: 1000, window: 20, initialWork: 3000, scoreHeight: 1, probers: [address], proberSetHeight: 1, proberRecordHeight: H, feeHeight: 1, minFee: 100000, blockLimitHeight: 1, strictBlockHeight: 1 };
  // Only A mines: a reorg over H may take results with it, and then nobody could say which. Reorgs are tried in tests/prober_outbox.rs
  for (const [port, peer] of [[A, B], [B, A]]) {
    const data = join(temp, 'd' + port);
    mkdirSync(data);
    writeFileSync(join(data, 'rules.json'), JSON.stringify(rules));
    run(NODE, ['--port', String(port), '--name', 'r' + port, '--peers', u(peer), '--rate', '3000', '--reward', wallet().address, '--data', data, '--discovery', '0', ...(port === B ? ['--mine', '0'] : [])]);
  }
  await new Promise((r) => proxy.listen(PROXY, '127.0.0.1', r));
  check('both nodes start with the rules', await until(async () => (await get(u(A) + '/status')) && (await get(u(B) + '/status')), 30), log.slice(-1500));
  const ids = [(await get(u(A) + '/status')).adres, (await get(u(B) + '/status')).adres];
  const before = await get(`${u(A)}/probe-list/${address}`);
  check('below H the node asks for single results', before?.compact === false && before.mined === 0 && before.nodes.length === 0, JSON.stringify(before));
  const prober = run(JJNET, ['prober', '--nodes', `${u(A)},${u(PROXY)}`, '--key', key, '--interval', '2', '--mail-wait', '1']);
  const reached = await until(async () => ((await get(u(A) + '/status'))?.yukseklik ?? 0) >= H + 60, 300);
  check(`the chain goes on 60 blocks above H = ${H}`, reached);
  prober.kill();
  // what waits in the queues enters a block: three more blocks, however long they take
  const stopped = (await get(u(A) + '/status'))?.yukseklik ?? 0;
  await until(async () => ((await get(u(A) + '/status'))?.yukseklik ?? 0) >= stopped + 3, 60);
  const chain = await get(u(A) + '/chain') ?? [];
  const txs = chain.flatMap((b) => b.txler.filter((t) => t.gon === address).map((t) => ({ height: b.yukseklik, t })));
  const single = txs.filter((x) => x.t.tur === 'deneme'), records = txs.filter((x) => x.t.tur === 'denemeler');
  check(`below H only single results (${single.length}), from H on only records (${records.length})`, single.length > 0 && records.length > 3 && single.every((x) => x.height < H) && records.every((x) => x.height >= H) && single.length + records.length === txs.length);
  check('at most one record per block', new Set(records.map((x) => x.height)).size === records.length);

  // read the results of both forms, by PROTOCOL.md
  const list = [], results = [];
  for (const { t } of txs) {
    if (t.tur === 'deneme') { results.push([t.dugum, t.is, t.basari]); continue; }
    const of = [];
    for (let i = 0; i < t.sonuc.length / 2; i++) of.push([list[i], parseInt(t.sonuc.slice(2 * i, 2 * i + 2), 16)]);
    for (let i = 0; i < t.yeni.length; i += 90) { list.push(t.yeni.slice(i, i + 88)); of.push([list.at(-1), parseInt(t.yeni.slice(i + 88, i + 90), 16)]); }
    for (const [node, b] of of) ['mesaj', 'site', 'mail', 'isim'].forEach((work, i) => { const v = b >> (6 - 2 * i) & 3; if (v) results.push([node, work, v === 2]); });
  }
  const message = (id) => results.filter(([n, w]) => n === id && w === 'mesaj').map((x) => x[2]);
  const got = message(ids[1]), text = (l) => l.map((x) => (x ? '+' : '-')).join('');
  // At H the prober gives up what is in no block, and says how many rounds that touches. The oldest of them can be in the chain in part: the last
  // round below H is shorter than the one before it then, and may have both message results, or only the one of the first node.
  // The last rounds may not be in the chain when the prober is stopped
  const said = [...log.matchAll(/given up, because not in a block: (\d+) results of (\d+) rounds/g)], givenUp = Number(said[0]?.[2] ?? -1);
  check(`the prober says once that it starts over at H (${said[0]?.[1]} results of ${givenUp} rounds given up)`, said.length === 1 && givenUp <= 4, JSON.stringify(said.map((x) => x[0])));
  const below = single.filter((x) => x.t.dugum === ids[1] && x.t.is === 'mesaj').length;
  const starts = single.flatMap((x, i) => (x.t.dugum === ids[0] && x.t.is === 'mesaj' ? [i] : [])), cut = single.length - starts.at(-1) < starts.at(-1) - starts.at(-2);
  const missing = givenUp - (cut && below === starts.length ? 1 : 0), want = text(expected.slice(0, below).concat(expected.slice(below + missing)));
  check(`every round once and in order, but for those given up (${below} below H, ${got.length - below} from H on, of ${expected.length} rounds)`, below > 4 && got.length - below > 4 && got.length >= want.length - 4 && text(got) === want.slice(0, got.length), `${text(got)} / ${text(expected)}`);
  // its result is the first of a round: a round that was cut right after it has only this one
  const more = message(ids[0]).length - got.length;
  check('the first node has one message result for each of these rounds', more === 0 || (more === 1 && cut && givenUp > 0 && starts.length === below + 1), String(more));
  check('the records name the two nodes by number', [...list].sort().join() === [...ids].sort().join(), JSON.stringify(list));

  const after = await get(`${u(A)}/probe-list/${address}`);
  check('/probe-list: records, the same list, the next sequence number', after?.compact === true && after.nodes.join() === list.join() && after.mined + after.waiting >= txs.length, JSON.stringify(after));
  const old = await (await fetch(u(A) + '/tx', { method: 'POST', body: JSON.stringify({ tx: probeTx(wallet(), ids[0], 'mesaj', true, 0) }) })).json();
  check('a single result is refused now', old.sonuc === 'kind', JSON.stringify(old));
  const metrics = await get(u(A) + '/metrics.json');
  check('/metrics.json counts both forms as probe transactions', metrics?.denemeIslemi >= txs.length, JSON.stringify(metrics?.islemTurleri));
  const same = await until(async () => { const [a, b] = await Promise.all([A, B].map((p) => get(u(p) + '/status'))); return a && b && a.tepe === b.tepe && JSON.stringify(a.puan) === JSON.stringify(b.puan) && a.puan.mesaj[ids[0]] > 0.6; }, 30);
  check('both nodes agree on tip and scores', same);
  check('no rejected block, no crash', !/MINED BLOCK REJECTED|panicked/.test(log), log.split('\n').filter((l) => /REJECTED|panicked/.test(l)).slice(0, 3).join(' | '));
} finally {
  for (const p of processes) p.kill();
  proxy.close();
  await sleep(700);
  try { rmSync(temp, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

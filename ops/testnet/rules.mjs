#!/usr/bin/env node
// Rules file of a public test network (docs/TESTNET.md). Node.js 21.7 or newer, no packages. Writes a file only with --out; changes no node.
//   node ops/testnet/rules.mjs make --network <name> --probers <key>,<key>,<key> [--initial-work <n>] --out rules.json
//       the rules of block 1. Every rule is on, except finality v2 and bonds. <key>: what `jjnet prober --key <file> --address` prints
//   node ops/testnet/rules.mjs check <rules.json> --program <jjnet> [--port 8230]
//       starts the real program with the file, in a temporary directory, without mining and without peers, and shows the rules hash it reports
//   node ops/testnet/rules.mjs pin <rules.json> --node http://127.0.0.1:7801 [--ahead 5760] --out rules-v2.json
//       later: adds finality v2. S is the node's newest final block, H lies --ahead blocks above the tip
//   node ops/testnet/rules.mjs bonds <rules-v2.json> --node http://127.0.0.1:7801 [--ahead 2880] --out rules-bonds.json
//       last: adds bonds
// Exit code 0: done. 1: refused, with the reason. 2: usage.
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// The value of every key, and why. A value that the private chain uses as well is marked "as there".
const RULES = (network, probers, initialWork) => ({
  network,                        // the root of the chain. A reset needs a NEW name: two networks with one name share their root
  networkSigHeight: 1,            // every transaction names the network, so none can be replayed on another one
  p2pEncryption: 'require',       // no plain HTTP between nodes
  difficulty: 16,                 // only written into blocks here, because every block has a time; in the file so that no node can have another one
  timedHeight: 1,                 // timestamps and difficulty adjustment
  blockTime: 60000,               // 60 s, as there: finality epochs, name years and bonds are counted in blocks, so another value would test other times
  window: 20,                     // blocks the difficulty looks back, as there
  timeHeight: 1,                  // blocks at most 3 minutes ahead of the clock
  scoreHeight: 1,                 // an untested node starts at 0.5, below the threshold of 0.6
  probers,                        // the keys that may write scores
  proberSetHeight: 1,             // one score column per prober; the middle one counts
  proberRecordHeight: 1,          // one record per prober and round instead of one transaction per result: 0.1 MB a day instead of 2.4 at 5 nodes
  finalityMin: 3,                 // smallest member set that makes a block final before finality v2. The private chain has 2; 3 is the program's default
  feeHeight: 1,                   // fees, strict transaction form, work stamps for mail and messages
  minFee: 100000,                 // 0.001 JJ, as there
  transferHeight: 1,              // names can be transferred
  nameCommitHeight: 1,            // names need a hidden commitment first
  blockLimitHeight: 1,            // at most 1000 transactions and 1,000,000 bytes per block
  strictBlockHeight: 1,           // a block has only fields that its hash covers; finality v2 needs it
  randomxHeight: 1,               // RandomX from the first block
  randomxVersion: 1,              // as there
  randomxEpoch: 2048,             // blocks per key, as there
  randomxLag: 64,                 // as there
  randomxInitialWork: initialWork, // work of the first four blocks; after that the difficulty follows the last 20 blocks
});
// About a minute for ONE mining thread (30 hashes per second measured, light mode). Too high a value only makes the first blocks slow
const INITIAL_WORK = 1800;
const EPOCH = 720, MEMBERS = 5;   // finalityEpochBlocks (default), members a network needs before finality v2 (docs/UPGRADING.md)

const stop = (text, code = 1) => { console.error(text); process.exit(code); };
const usage = () => stop(readFileSync(new URL(import.meta.url), 'utf8').split('\n').slice(1, 13).map((l) => l.replace(/^\/\/ ?/, '')).join('\n'), 2);
const hash = (rules) => createHash('sha256').update(JSON.stringify(rules)).digest('hex');       // the canonical form: compact JSON in the order of the file
const [command, ...rest] = process.argv.slice(2), opt = {}, files = [];
for (let i = 0; i < rest.length; i++) if (rest[i].startsWith('--')) opt[rest[i].slice(2)] = rest[++i] ?? usage(); else files.push(rest[i]);
const whole = (name, otherwise) => { if (opt[name] === undefined) return otherwise; const n = Number(opt[name]); if (!Number.isSafeInteger(n) || n < 1) stop(`--${name} must be a whole number above 0`); return n; };
const read = () => { if (!files[0]) usage(); try { const r = JSON.parse(readFileSync(files[0], 'utf8')); if (r && typeof r === 'object' && !Array.isArray(r)) return r; } catch (e) { stop(`${files[0]}: ${e.message}`); } return stop(`${files[0]} is not a rules file`); };
const get = async (path) => { const url = (opt.node ?? usage()).replace(/\/$/, '') + path; try { const r = await fetch(url, { signal: AbortSignal.timeout(10000) }); if (r.ok) return await r.json(); stop(`${url}: ${r.status}`); } catch (e) { stop(`${url}: ${e.message}`); } };
function write(rules) {
  if (!opt.out) usage();
  if (existsSync(opt.out)) stop(`${opt.out} exists; a rules file is never overwritten`);
  writeFileSync(opt.out, JSON.stringify(rules, null, 2) + '\n');
  console.log(`${opt.out}\nrules hash ${hash(rules)}\nnext: node ops/testnet/rules.mjs check ${opt.out} --program <jjnet>`);
}
// The node must run exactly the rules that are being changed
async function running(rules) {
  const s = await get('/status');
  if (s.rulesHash !== hash(rules)) stop(`the node runs other rules: ${s.rulesHash}, the file has ${hash(rules)}`);
  return s;
}

if (command === 'make') {
  const network = opt.network ?? usage(), probers = (opt.probers ?? usage()).split(',').map((p) => p.trim()).filter(Boolean);
  if (!/^[a-z0-9-]{1,32}$/.test(network)) stop('--network: lower-case letters, digits and hyphens, at most 32');
  for (const p of probers) if (!/^302a300506032b6570032100[0-9a-f]{64}$/.test(p)) stop(`not a prober address (88 hex characters, as "jjnet prober --key <file> --address" prints it): ${p}`);
  if (new Set(probers).size !== probers.length) stop('a prober key is listed twice; it would still count once');
  if (probers.length < 3 || probers.length % 2 === 0) stop('an odd number of prober keys, at least 3 (docs/PROBERS.md)');
  write(RULES(network, probers, whole('initial-work', INITIAL_WORK)));
} else if (command === 'check') {
  const rules = read(), port = whole('port', 8230), dir = mkdtempSync(join(tmpdir(), 'jj-rules-'));
  let log = '', child;
  const end = async (text, code) => {
    if (child && child.exitCode === null) { const gone = new Promise((r) => child.once('exit', r)); child.kill(); await gone; }
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    (code ? console.error : console.log)(text); process.exit(code);
  };
  writeFileSync(join(dir, 'rules.json'), readFileSync(files[0]));
  child = spawn(opt.program ?? usage(), ['node', '--port', String(port), '--data', dir, '--network', rules.network ?? '', '--rules-hash', hash(rules), '--mine', '0', '--discovery', '0', '--exit-with-parent'], { stdio: ['pipe', 'pipe', 'pipe'] });
  child.on('error', (e) => end(`${opt.program}: ${e.message}`, 1));
  for (const s of [child.stdout, child.stderr]) s.on('data', (d) => { log += d; });
  let status = null;
  for (let i = 0; i < 120 && !status && child.exitCode === null; i++) {
    await new Promise((r) => setTimeout(r, 250));
    try { const r = await fetch(`http://127.0.0.1:${port}/status`, { signal: AbortSignal.timeout(2000) }); if (r.ok) status = await r.json(); } catch {}
  }
  if (!status) await end(`REFUSED by the program:\n${log}`, 1);
  if (status.adres === undefined || !log.includes('rules hash')) await end('another node answered on this port; use --port', 1);
  if (status.rulesHash !== hash(rules)) await end(`the program reports ${status.rulesHash}, this script computes ${hash(rules)}`, 1);
  const v2 = rules.finalityV2Height ? `from block ${rules.finalityV2Height}` + (rules.finalityV2Start ? `, start block ${rules.finalityV2Start.height}` : '') : 'not set';
  await end([`the program ${status.version} loads the file`, `network       ${rules.network}`, `rules hash    ${status.rulesHash}`, `encryption    ${status.p2p.mode}`, `probers       ${rules.probers?.length}`,
    `first work    ${status.gerekenIs}`, `finality v2   ${v2}`, `bonds         ${rules.bondHeight ? 'from block ' + rules.bondHeight : 'not set'}`].join('\n'), 0);
} else if (command === 'pin') {
  const rules = read(), ahead = whole('ahead', 5760), s = await running(rules);
  if (rules.finalityV2Height) stop('the file has finalityV2Height already');
  if (ahead <= 3 * EPOCH) stop(`--ahead must be above ${3 * EPOCH}: every member has to restart with the new file more than ${2 * EPOCH} blocks before H (docs/UPGRADING.md)`);
  const members = Object.entries(s.puan.mesaj ?? {}).filter(([, p]) => p >= 0.6).map(([a]) => a);
  if (members.length < MEMBERS) stop(`only ${members.length} scored members, ${MEMBERS} are needed`);
  // S: the newest block that is final under the rule in force
  let b = await get('/block/' + s.tepe);
  if (s.yukseklik - s.kilitYuksekligi > 100 || s.kilitYuksekligi < 1) stop(`the newest final block is ${s.kilitYuksekligi}, the tip ${s.yukseklik}: finality must work first`);
  while (b.yukseklik > s.kilitYuksekligi) b = await get('/block/' + b.onceki);
  const out = { ...rules, finalityV2Height: s.yukseklik + ahead, finalityV2Start: { height: b.yukseklik, hash: b.hash } };
  console.log(`S = block ${b.yukseklik} ${b.hash}\nH = ${out.finalityV2Height}, in about ${(ahead * (rules.blockTime ?? 60000) / 86400000).toFixed(1)} days\n${members.length} scored members. Ask who runs each one: at least 3 operators. The program cannot see that:`);
  for (const a of members) console.log(`  ${a}  ${s.puan.mesaj[a].toFixed(2)}`);
  write(out);
} else if (command === 'bonds') {
  const rules = read(), ahead = whole('ahead', 2880), s = await running(rules), v2 = s.finalityV2;
  if (rules.bondHeight) stop('the file has bondHeight already');
  if (!v2?.active) stop('finality v2 is not active yet');
  if (v2.halted || v2.recovery || v2.warning) stop('finality v2 does not work normally now (halted, recovery or no new finals); bonds would not help');
  if (v2.epochSetSize < MEMBERS) stop(`only ${v2.epochSetSize} members, ${MEMBERS} are needed, run by at least 3 operators`);
  if (ahead < EPOCH) stop(`--ahead must be at least ${EPOCH}`);
  write({ ...rules, bondHeight: s.yukseklik + ahead });
} else usage();

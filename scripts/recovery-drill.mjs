#!/usr/bin/env node
// Recovery drill (docs/UPGRADING.md). Node.js 21.7 or newer, no packages.
//   node scripts/recovery-drill.mjs check <data directory> [--rules-hash <sha256>]
//       reads a data directory (of a stopped node, or a backup) and says what a node would do with it. Writes nothing, starts
//       nothing. The node itself skips damaged lines without a word, so run this after a crash and on every backup you rely on.
//       Exit code 0: nothing found, 1: problems. It checks form and links, not the rules: for those use verify-chain.
//   node scripts/recovery-drill.mjs run --program <jjnet>
//       plays the cases on two throwaway local nodes (ports 7640, 7641 and 7650, 7651; temporary folder): a damaged chain file, a
//       missing rules file, a restored backup. Exit code 1 if a case does not recover from a peer; known weak points print as GAP.
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const sha = (s) => createHash('sha256').update(s).digest('hex');
// the supervisor's backup files, and the vote log, which it leaves out (docs/UPGRADING.md)
const BACKUP = ['zincir.jsonl', 'rules.json', 'kilit.json', 'kimlik.json', 'hizmet.jsonl', 'oy-kaydi.jsonl', 'dosya'];
const utf8 = (bytes) => { try { return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes); } catch { return null; } };
const parse = (s) => { try { return JSON.parse(s); } catch { return undefined; } };

export function check(dir, wantedHash) {
  const problems = [], info = [], path = (f) => join(dir, f);
  let root = null;
  if (!existsSync(path('rules.json'))) problems.push('rules.json is missing: with --network or a reachable peer of a named network the node refuses to start; with neither it starts WITHOUT rules. Put the file back or use --rules-hash');
  else {
    const text = utf8(readFileSync(path('rules.json'))), rules = text === null ? undefined : parse(text);
    if (!rules || typeof rules !== 'object' || Array.isArray(rules)) problems.push('rules.json is broken: the node refuses to start');
    else {
      const h = sha(JSON.stringify(rules));
      info.push(`rules hash ${h}`);
      if (wantedHash && h !== wantedHash) problems.push(`rules.json has another hash than ${wantedHash}`);
      root = rules.network ? sha('JJ ag ' + rules.network) : '0';
    }
  }
  if (!existsSync(path('zincir.jsonl'))) problems.push('zincir.jsonl is missing: the node downloads the chain from its peers; without peers it starts at height 0');
  else {
    const bytes = readFileSync(path('zincir.jsonl')), text = utf8(bytes);
    if (text === null) problems.push('zincir.jsonl is not valid UTF-8: the node ignores the WHOLE file, at every start. Restore it from a backup or move it away');
    const lines = (text ?? bytes.toString('latin1')).split('\n'), bad = [], orphan = [], known = new Set();
    let top = 0, last = 0;
    const cut = lines.pop() !== '';
    if (cut) { problems.push('zincir.jsonl does not end with a line break: the last line was cut off. The next block would be written onto it and be lost at the start after that. Remove the cut-off line before starting'); }
    lines.forEach((l, i) => {
      if (!l.trim()) return;
      const b = parse(l);
      if (!b || typeof b !== 'object' || typeof b.hash !== 'string' || typeof b.onceki !== 'string' || !Number.isInteger(b.yukseklik)) { bad.push(i + 1); return; }
      if (b.yukseklik === 1 ? root !== null && b.onceki !== root : !known.has(b.onceki)) { orphan.push(i + 1); return; }
      known.add(b.hash); top = Math.max(top, b.yukseklik); last = i + 1;
    });
    const some = (l) => l.slice(0, 5).join(', ') + (l.length > 5 ? ` and ${l.length - 5} more` : '');
    if (bad.length) problems.push(`zincir.jsonl: not a block: line ${some(bad)}. The node skips such lines without a word`);
    if (orphan.length) problems.push(`zincir.jsonl: no parent before it: line ${some(orphan)}. The node skips such blocks (harmless if the same heights follow again further down)`);
    info.push(text === null ? 'a node reaches height 0 from this file' : `a node reaches height ${top} at most from this file (${lines.length} lines, the last usable one is ${last})`);
  }
  if (!existsSync(path('kimlik.json'))) problems.push('kimlik.json is missing: the node starts with a NEW identity');
  else if (typeof parse(utf8(readFileSync(path('kimlik.json'))) ?? '')?.gizli !== 'string') problems.push('kimlik.json is broken: the node does not start');
  if (existsSync(path('oy-kaydi.jsonl'))) {
    const text = utf8(readFileSync(path('oy-kaydi.jsonl')));
    const bad = text === null ? 0 : text.split('\n').findIndex((l) => { const v = l.trim() ? parse(l)?.oy : undefined; return l.trim() && (typeof v !== 'string' || !/^kilit2\|[0-9a-f]+\|\d+\|[0-9a-f]{64}\|\d+\|[0-9a-f]{64}$/.test(v) || (root !== null && v.split('|')[1] !== root)); }) + 1;
    if (text === null) problems.push('oy-kaydi.jsonl (vote log) is not valid UTF-8. Do NOT start a member node on it: a release without the vote quarantine treats it as empty and may sign conflicting votes');
    else if (bad) problems.push(`oy-kaydi.jsonl (vote log) is broken, or of another network, at line ${bad}: the node does not vote`);
    else if (text && !text.endsWith('\n')) problems.push('oy-kaydi.jsonl (vote log) does not end with a line break: the next vote would be written onto the last line');
    info.push('vote log present');
  } else info.push('no vote log: if this identity ever signed finality v2 votes, they are forgotten here');
  return { problems, info };
}

// ---------------------------------------------------------------- run: two throwaway nodes
async function run(program) {
  const [A, B] = [7640, 7641], temp = mkdtempSync(join(tmpdir(), 'jj-drill-')), procs = new Map();
  const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
  const u = (port) => 'http://127.0.0.1:' + port;
  const get = async (port, p) => { try { const r = await fetch(u(port) + p, { signal: AbortSignal.timeout(4000) }); return r.ok ? await r.json() : null; } catch { return null; } };
  const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return true; await sleep(300); } return false; };
  const start = (port, dir, options) => {
    const p = spawn(program, ['node', '--port', String(port), '--name', 'drill' + port, '--data', dir, '--difficulty', '8', '--discovery', '0', ...options], { stdio: ['ignore', 'pipe', 'pipe'] });
    p.log = ''; for (const s of [p.stdout, p.stderr]) s.on('data', (x) => { p.log += x; });
    p.on('error', (e) => { p.log += e; p.ended = true; });
    p.done = new Promise((c) => p.on('close', (code) => { p.ended = true; c(code); }));
    procs.set(port, p); return p;
  };
  const stop = async (port) => { const p = procs.get(port); if (p && !p.ended) { p.kill(); await p.done; } procs.delete(port); };
  const height = async (port) => (await get(port, '/tip'))?.yukseklik ?? -1;
  // the node prints "ready ... height=N" after it has read the chain file and before any peer can add to it
  const readyHeight = async (p) => { await until(() => p.ended || / height=(\d+)/.test(p.log), 60000); const m = p.log.match(/ ready .* height=(\d+)/); return m ? Number(m[1]) : null; };
  const net = ['--network', 'drill-1', '--mine', '0'], peer = ['--peers', u(A)];
  let failed = 0;
  const must = (name, ok, extra = '') => { if (!ok) failed++; console.log(`  ${ok ? 'ok   ' : 'FAIL '} ${name}${ok || !extra ? '' : ' -> ' + extra}`); };
  const gap = (is, text, good) => console.log(is ? `  GAP   ${text}` : `  ok    ${good}`);
  const caughtUp = () => until(async () => { const t = await get(A, '/tip'); return t?.yukseklik > 0 && !!(await get(B, '/block/' + t.tepe)); }, 60000);
  try {
    start(A, join(temp, 'a'), ['--network', 'drill-1', '--block-time', '1']);
    if (!(await until(async () => (await height(A)) >= 1, 60000))) throw new Error('node A does not produce blocks: ' + procs.get(A).log.slice(-500));
    const hash = (await get(A, '/status')).rulesHash, good = join(temp, 'good');
    start(B, good, [...net, ...peer, '--rules-hash', hash]);
    if (!(await until(async () => (await height(B)) >= 12, 120000))) throw new Error('node B does not follow: ' + procs.get(B).log.slice(-500));
    const address = (await get(B, '/status')).adres;
    await stop(B);
    const before = check(good, hash);
    must('the undamaged copy has no findings', before.problems.length === 0, before.problems.join('; '));
    const full = await readyHeight(start(B, good, net)); await stop(B);
    must(`the undamaged copy loads (height ${full})`, full >= 12);
    const copy = (name, files) => { const d = join(temp, name); if (!files) cpSync(good, d, { recursive: true }); else { mkdirSync(d); for (const f of files) if (existsSync(join(good, f))) cpSync(join(good, f), join(d, f), { recursive: true }); } return d; };

    const chainCase = async (name, damage) => {
      console.log(name);
      const d = copy(name.replace(/\W+/g, '-')), f = join(d, 'zincir.jsonl');
      writeFileSync(f, damage(readFileSync(f)));
      must('`check` finds it', check(d, hash).problems.length > 0);
      const p = start(B, d, [...net, ...peer]), h1 = await readyHeight(p);
      must(`starts at height ${h1} (was ${full}) and catches up from its peer`, h1 !== null && await caughtUp(), p.log.slice(-300));
      gap(h1 < full && !/corrupt|damaged|broken/i.test(p.log), 'the log does not say that part of the file was skipped', 'the log says what was skipped');
      await sleep(3000); const reached = await height(B); await stop(B);
      const again = await readyHeight(start(B, d, net)); await stop(B);
      gap(again < reached, `started again without a peer it is back at ${again}, after it had reached ${reached}`, `started again it keeps its ${again} blocks`);
    };
    await chainCase('chain file, last line cut off', (b) => b.subarray(0, b.length - 40));
    await chainCase('chain file, a damaged line in the middle', (b) => { const l = b.toString().split('\n'); l[5] = l[5].slice(10); return Buffer.from(l.join('\n')); });
    await chainCase('chain file, one byte that is not UTF-8', (b) => { const c = Buffer.from(b); c[c.length - 30] = 0xff; return c; });

    console.log('rules file missing');
    const d = copy('no-rules'); rmSync(join(d, 'rules.json'));
    let p = start(B, d, [...net, ...peer]);
    must('with --network: refuses to start and says why', (await Promise.race([p.done, sleep(30000)])) === 3 && /RULES MISSING/.test(p.log), p.log.slice(-300)); await stop(B);
    p = start(B, d, ['--mine', '0']); const bare = await readyHeight(p); await stop(B);
    gap(bare !== null, `without --network and without a peer it starts, with no rules, at height ${bare}`, 'without --network it refuses too');
    p = start(B, d, [...net, ...peer, '--rules-hash', hash]);
    must(`with --rules-hash it takes the file from a peer and keeps its chain`, (await readyHeight(p)) === full && existsSync(join(d, 'rules.json')) && await caughtUp(), p.log.slice(-300)); await stop(B);

    console.log('restored backup');
    const r = copy('restored', BACKUP);
    p = start(B, r, [...net, ...peer]);
    must('starts from the backup files alone, with the same identity, and catches up', (await readyHeight(p)) === full && (await get(B, '/status'))?.adres === address && await caughtUp(), p.log.slice(-300));
    console.log('  note  finality votes are not part of this drill: these nodes are no members. Read "Restoring a member node" in docs/UPGRADING.md');
  } finally {
    for (const port of [...procs.keys()]) await stop(port);
    rmSync(temp, { recursive: true, force: true, maxRetries: 5 });
  }
  console.log(failed ? `${failed} FAILED` : 'every case recovered from a peer');
  return failed ? 1 : 0;
}

const a = process.argv.slice(2), option = (n) => { const i = a.indexOf(n); return i >= 0 ? a[i + 1] : undefined; };
if (a[0] === 'check' && a[1] && !a[1].startsWith('--')) {
  if (!existsSync(a[1])) { console.error('no such directory: ' + a[1]); process.exit(2); }
  const { problems, info } = check(a[1], option('--rules-hash'));
  for (const x of info) console.log('  info     ' + x);
  for (const x of problems) console.log('  PROBLEM  ' + x);
  console.log(problems.length ? `${problems.length} problem(s)` : 'nothing found');
  process.exit(problems.length ? 1 : 0);
} else if (a[0] === 'run' && option('--program')) process.exit(await run(option('--program')));
else { console.error('usage: recovery-drill.mjs check <data directory> [--rules-hash <sha256>] | run --program <jjnet>'); process.exit(2); }

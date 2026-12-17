#!/usr/bin/env node
// Recovery drill (docs/UPGRADING.md). Node.js 21.7 or newer, no packages.
//   node scripts/recovery-drill.mjs check <data directory> [--rules-hash <sha256>]
//       reads a data directory (of a stopped node, or a backup) and says what a node would do with it. Writes nothing, starts
//       nothing. Run it after a crash and on every backup you rely on. NOTE: the node deals with it by itself, or you should know it.
//       PROBLEM: you have to act. Exit code 0: no problem, 1: problems. It checks form and links, not the rules: for those use verify-chain.
//   node scripts/recovery-drill.mjs run --program <jjnet>
//       plays the cases on two throwaway local nodes (ports 8200, 8201 and 8210, 8211; temporary folder): a damaged chain file, a
//       missing rules file, a restored backup. Exit code 1 if a node does not behave as documented.
import { createHash } from 'node:crypto';
import { spawn, spawnSync } from 'node:child_process';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const sha = (s) => createHash('sha256').update(s).digest('hex');
// src/supervisor.rs BACKUP_FILES and the site files; vote-log-marker.json is never in a backup
const BACKUP = ['zincir.jsonl', 'rules.json', 'join.json', 'kilit.json', 'kimlik.json', 'noise-key.json', 'peer-ids.json', 'hizmet.jsonl', 'zarflar.jsonl', 'finality-halt.json', 'oy-kaydi.jsonl', 'dosya'];
const utf8 = (bytes) => { try { return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes); } catch { return null; } };
const parse = (s) => { try { return s === null ? undefined : JSON.parse(s); } catch { return undefined; } };
const object = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
// the lines of a file that are not empty: number, text (null: not UTF-8), byte offset, and whether the line end is there
function lines(bytes) {
  const l = [];
  for (let at = 0, n = 1; at < bytes.length; n++) {
    const end = bytes.indexOf(10, at), stop = end < 0 ? bytes.length : end, text = utf8(bytes.subarray(at, stop));
    if (text === null || text.trim()) l.push({ n, text, offset: at, ended: end >= 0 });
    at = stop + 1;
  }
  return l;
}

function check(dir, wantedHash) {
  const problems = [], notes = [], info = [], path = (f) => join(dir, f), has = (f) => existsSync(path(f));
  const some = (l) => l.slice(0, 5).join(', ') + (l.length > 5 ? ` and ${l.length - 5} more` : '');
  let root = null;
  if (!has('rules.json')) problems.push(has('zincir.jsonl') ? 'rules.json is missing beside a chain: the node refuses to start. Put the file back, or use --rules-hash and a peer' : 'rules.json is missing: a node joins a named network only with this file or with --rules-hash');
  else {
    const rules = parse(utf8(readFileSync(path('rules.json'))));
    if (!object(rules)) problems.push('rules.json is broken: the node refuses to start');
    else {
      const h = sha(JSON.stringify(rules));
      info.push(`rules hash ${h}`);
      if (wantedHash && h !== wantedHash) problems.push(`rules.json has another hash than ${wantedHash}`);
      root = rules.network ? sha('JJ ag ' + rules.network) : '0';
    }
  }
  if (!has('zincir.jsonl')) problems.push('zincir.jsonl is missing: the node downloads the chain from its peers; without peers it starts at height 0');
  else {
    const all = lines(readFileSync(path('zincir.jsonl'))), known = new Set(), odd = [];
    const bad = all.findIndex((l) => !object(parse(l.text)));
    let top = 0, last = 0;
    // as chain_file.rs at the start: damage in the last line is cut off, damage anywhere else stops the start
    if (bad >= 0 && bad === all.length - 1) notes.push(`zincir.jsonl: the last line (byte ${all[bad].offset}) was cut off by a crash. The node removes it at the start, keeps it as zincir.jsonl.torn-${all[bad].offset}, and fetches the block again`);
    else if (bad >= 0) problems.push(`zincir.jsonl is damaged at byte ${all[bad].offset} (line ${all[bad].n}${all[bad].text === null ? ', not UTF-8' : ''}): the node refuses to start. Run jjnet repair-chain --data <directory>, or restore a backup`);
    for (const l of bad < 0 ? all : all.slice(0, bad)) {
      const b = parse(l.text);
      if (typeof b.hash !== 'string' || !Number.isInteger(b.yukseklik) || (b.yukseklik === 1 ? root !== null && b.onceki !== root : !known.has(b.onceki))) { odd.push(l.n); continue; }
      known.add(b.hash); top = Math.max(top, b.yukseklik); last = l.n;
    }
    if (odd.length) problems.push(`zincir.jsonl: no parent before it: line ${some(odd)}. The node does not use such blocks, warns, and fetches them from peers (harmless if the same heights follow again further down)`);
    info.push(`a node reaches height ${top} at most from this file (${all.length} lines, the last usable one is ${last})`);
  }
  if (!has('kimlik.json')) problems.push('kimlik.json is missing: the node starts with a NEW identity');
  else if (typeof parse(utf8(readFileSync(path('kimlik.json'))))?.gizli !== 'string') problems.push('kimlik.json is broken: the node does not start');
  if (!has('noise-key.json')) notes.push('noise-key.json is missing: the node makes a new transport key, and peers that know this identity refuse it for up to 30 days');
  const marker = has('vote-log-marker.json');
  if (has('oy-kaydi.jsonl')) {
    const all = lines(readFileSync(path('oy-kaydi.jsonl'))), vote = (l) => parse(l.text)?.oy;
    const good = (l) => /^kilit2\|[0-9a-f]+\|\d+\|[0-9a-f]{64}\|\d+\|[0-9a-f]{64}$/.test(vote(l) ?? '');
    const bad = all.findIndex((l) => !good(l)), other = root === null ? -1 : all.findIndex((l) => good(l) && vote(l).split('|')[1] !== root);
    if (bad >= 0 && bad === all.length - 1 && !all[bad].ended) notes.push('oy-kaydi.jsonl (vote log): the last line was cut off by a crash. The node removes it and keeps it beside the log; that vote was never sent');
    else if (bad >= 0) problems.push(`oy-kaydi.jsonl (vote log) is damaged at line ${all[bad].n}, byte ${all[bad].offset}: the node does not vote`);
    if (other >= 0) problems.push(`oy-kaydi.jsonl (vote log) is of another network (line ${all[other].n}): the node does not vote`);
    info.push(`vote log with ${all.filter(good).length} votes`);
    if (!marker) notes.push('a vote log without vote-log-marker.json: as it should be in a backup. A node started on it withholds its finality votes until that is safe (docs/UPGRADING.md)');
  } else if (!marker) notes.push('no vote log and no vote-log-marker.json: with finality v2 in the rules, a node started on this directory withholds its finality votes until that is safe (docs/UPGRADING.md)');
  if (marker) notes.push('vote-log-marker.json is here: right in the directory the node always used. If this is a copy or a restored disk image, delete it before the node starts');
  if (has('finality-halt.json')) notes.push('finality-halt.json is here: the node stopped on conflicting finals, or an operator decided about it (README.md, "The limit W")');
  for (const f of ['hizmet.jsonl', 'zarflar.jsonl'].filter(has)) {          // independent records (chain_file.rs `records`)
    const all = lines(readFileSync(path(f))), bad = all.filter((l) => !object(parse(l.text))), end = bad.length > 0 && bad.at(-1) === all.at(-1);
    if (end) notes.push(`${f}: the last line was cut off by a crash. The node removes it and keeps it beside the file`);
    if (bad.length - end > 0) notes.push(`${f}: ${bad.length - end} damaged lines, the first is line ${bad[0].n}. The node skips them, uses the rest, and keeps the damaged file`);
  }
  const aside = readdirSync(dir).filter((f) => /^(zincir|oy-kaydi|hizmet|zarflar)\.jsonl\.(torn|damaged)/.test(f));
  if (aside.length) info.push('kept from earlier repairs: ' + aside.join(', '));
  return { problems, notes, info };
}

// ---------------------------------------------------------------- run: two throwaway nodes
async function run(program) {
  const [A, B] = [8200, 8201], temp = mkdtempSync(join(tmpdir(), 'jj-drill-')), procs = new Map();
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
  const readyHeight = async (p) => { await until(() => p.ended || / ready .* height=\d+/.test(p.log), 60000); const m = p.log.match(/ ready .* height=(\d+)/); return m ? Number(m[1]) : null; };
  const net = ['--network', 'drill-1', '--mine', '0'], peer = ['--peers', u(A)];
  let failed = 0;
  const must = (name, ok, extra = '') => { if (!ok) failed++; console.log(`  ${ok ? 'ok  ' : 'FAIL'}  ${name}${ok || !extra ? '' : ' -> ' + extra}`); };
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
    must('`check` has no problem with the undamaged copy', before.problems.length === 0, before.problems.join('; '));
    const full = await readyHeight(start(B, good, net)); await stop(B);
    must(`the undamaged copy loads (height ${full})`, full >= 12);

    const copy = (name, files) => { const d = join(temp, name); if (!files) cpSync(good, d, { recursive: true }); else { mkdirSync(d); for (const f of files) if (existsSync(join(good, f))) cpSync(join(good, f), join(d, f), { recursive: true }); } return d; };
    const damaged = (name, change) => { console.log('chain file, ' + name); const d = copy(name.replace(/\W+/g, '-')), f = join(d, 'zincir.jsonl'); writeFileSync(f, change(readFileSync(f))); return d; };
    const middle = (b, change) => { const l = b.toString('latin1').split('\n'); l[5] = change(l[5]); return Buffer.from(l.filter((x) => x !== null).join('\n'), 'latin1'); };
    // a start that has to fail: exit code and log
    const refused = async (options, d) => { const p = start(B, d, options), code = await Promise.race([p.done, sleep(30000)]); await stop(B); return { code, log: p.log }; };
    // starts with the peer, catches up, and a later start without a peer still has all of it
    const recovers = async (d, low) => {
      const p = start(B, d, [...net, ...peer]), h = await readyHeight(p);
      must(`starts at height ${h} (was ${full}) and catches up from its peer`, h !== null && h >= low && await caughtUp(), p.log.slice(-300));
      // a block that is newer than the copy; how long the peer needs for one is chance
      for (let i = 0; i < 60 && ((await height(B)) ?? 0) <= full; i++) await sleep(1000);
      await sleep(2000); const reached = await height(B); await stop(B);
      const again = await readyHeight(start(B, d, net)); await stop(B);
      must(`started again without a peer it keeps what it had (${again}, had ${reached})`, reached > full && again >= reached);
      return p.log;
    };

    let d = damaged('last line cut off', (b) => b.subarray(0, b.length - 40)), c = check(d, hash);
    must('`check` notes it and has no problem', c.notes.some((x) => x.includes('cut off')) && !c.problems.length, c.problems.join('; '));
    const said = await recovers(d, full - 1);
    must('the log says so and the cut-off end is kept', /WARNING: CHAIN FILE/.test(said) && readdirSync(d).some((f) => f.startsWith('zincir.jsonl.torn-')), said.slice(0, 600));

    for (const [name, change] of [['a broken line in the middle', (l) => l.slice(10)], ['a byte in the middle that is not UTF-8', (l) => l.slice(0, 20) + '\xff' + l.slice(21)]]) {
      d = damaged(name, (b) => middle(b, change));
      must('`check` finds it', check(d, hash).problems.some((x) => x.includes('refuses to start')));
      const r = await refused([...net, ...peer], d);
      must('the node refuses to start and names the command', r.code === 3 && /CHAIN FILE DAMAGED/.test(r.log) && /repair-chain/.test(r.log), r.log.slice(-400));
      const fix = spawnSync(program, ['repair-chain', '--data', d], { encoding: 'utf8' });
      must('repair-chain leaves a whole file and keeps the damaged one', fix.status === 0 && existsSync(join(d, 'zincir.jsonl.damaged')) && !check(d, hash).problems.length, fix.stdout + fix.stderr);
      await recovers(d, 5);
    }

    d = damaged('a line in the middle is gone', (b) => middle(b, () => null));
    must('`check` finds it', check(d, hash).problems.some((x) => x.includes('no parent')));
    const warned = await recovers(d, 5);
    must('the log says once from which line on blocks are not used', warned.split('WARNING: CHAIN FILE').length === 2 && /the first at line 6 /.test(warned), warned.slice(0, 900));
    const later = start(B, d, net); await readyHeight(later); await stop(B);
    must('a later start does not warn again: the blocks are back', !/WARNING: CHAIN FILE/.test(later.log), later.log.slice(0, 900));

    console.log('rules file missing');
    d = copy('no-rules'); rmSync(join(d, 'rules.json'));
    for (const [what, options] of [['with --network and a peer', [...net, ...peer]], ['without --network, without a peer', ['--mine', '0']]]) {
      const r = await refused(options, d);
      must(`${what}: refuses to start and says why`, r.code === 3 && /RULES MISSING/.test(r.log) && !existsSync(join(d, 'rules.json')), r.log.slice(-300));
    }
    let p = start(B, d, [...net, ...peer, '--rules-hash', hash]);
    must('with --rules-hash it takes the file from a peer and keeps its chain', (await readyHeight(p)) === full && existsSync(join(d, 'rules.json')) && await caughtUp(), p.log.slice(-300)); await stop(B);

    console.log('restored backup');
    d = copy('restored', BACKUP); c = check(d, hash);
    must('`check` has no problem with the backup files', !c.problems.length, c.problems.join('; '));
    p = start(B, d, [...net, ...peer]);
    must('starts from the backup files alone, with the same identity, and catches up', (await readyHeight(p)) === full && (await get(B, '/status'))?.adres === address && await caughtUp(), p.log.slice(-300));
    console.log('  note  finality votes are not part of this drill: these nodes are no members. Read "Restoring a member node" in docs/UPGRADING.md');
  } finally {
    for (const port of [...procs.keys()]) await stop(port);
    rmSync(temp, { recursive: true, force: true, maxRetries: 5 });
  }
  console.log(failed ? `${failed} FAILED` : 'every case went as documented');
  return failed ? 1 : 0;
}

const a = process.argv.slice(2), option = (n) => { const i = a.indexOf(n); return i >= 0 ? a[i + 1] : undefined; };
if (a[0] === 'check' && a[1] && !a[1].startsWith('--')) {
  if (!existsSync(a[1])) { console.error('no such directory: ' + a[1]); process.exit(2); }
  const { problems, notes, info } = check(a[1], option('--rules-hash'));
  for (const x of info) console.log('  info     ' + x);
  for (const x of notes) console.log('  NOTE     ' + x);
  for (const x of problems) console.log('  PROBLEM  ' + x);
  console.log(problems.length ? `${problems.length} problem(s)` : 'no problem found');
  process.exit(problems.length ? 1 : 0);
} else if (a[0] === 'run' && option('--program')) process.exit(await run(option('--program')));
else { console.error('usage: recovery-drill.mjs check <data directory> [--rules-hash <sha256>] | run --program <jjnet>'); process.exit(2); }

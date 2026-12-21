// Bad days: what happens to nodes in the real world, all at once or one after the other. At the end one question: did all nodes meet on one chain by
// themselves, and how long did it take? Runs every night on GitHub Actions (.github/workflows/bad-day.yml), not with every push.
//
// The world: a seed that everybody can reach, and homes, which nobody can (as behind a router; they name an address at which nobody answers). Each home reaches
// the seed over a line of its own, with delay and lost connections. Time is short here: a block every few hundred milliseconds instead of every minute. But on a
// line with 60 ms each way one block takes about half a second to hand over, so a miner behind such a line must be slower than that, as it is in reality.
//
// A new finding from a real network is one more line in SCENARIOS. The words of `story`:
//   blocks N [who]   wait until the highest node (or `who`) has N blocks more      wait S        S seconds
//   cut WHO          its line is down, the node runs on; `mend WHO`: up again       off WHO       the power fails; `on WHO`: it starts again
//   storm S          for S seconds lines go down and up and homes lose power, by chance
// WHO: seed, a home, or homes (all of them). When the story is over everything is up again, and the clock runs.
//
// Usage: node tests/e2e/bad-day.mjs [--only <text>] [--seed <number>] [--old <jjnet>]     (program: target/release/jjnet, or JJNET)
//   --old: runs the scenarios marked `since` with that program instead, a version from before the fix. They must NOT end well: so this suite shows that it
//   still notices the faults it was written for.
import { spawn } from 'node:child_process';
import net from 'node:net';
import { mkdtempSync, writeFileSync, mkdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { waitUntil } from './lib/wait.mjs';

// `homes`: name -> share of the mining. `line`: ms each way, and how many of 1000 connections break, for all; `lines`: for single homes. `within`: seconds the nodes have to meet. `block`: ms
const DAY = { homes: { miner: 1, follower: 0 }, line: [20, 0], block: 400, within: 120, lines: {} };
const SCENARIOS = [
  { name: 'one block of an unreachable miner is lost', seen: '17.12.2026', since: '0.2.0', story: 'blocks 10, cut miner, blocks 1 miner, mend miner' },
  { name: 'a node is 476 blocks behind on a slow line', seen: '21.12.2026', since: '0.2.0', lines: { follower: [60, 25] }, story: 'blocks 10, off follower, blocks 476, on follower', within: 90 },
  { name: 'the miner is alone for 472 blocks', seen: '21.12.2026', since: '0.2.0', story: 'blocks 10, cut miner, blocks 472 miner, mend miner', within: 300 },
  { name: 'a long weekend: a node is off for 2900 blocks', lines: { follower: [60, 25] }, block: 200, story: 'blocks 10, off follower, blocks 2900, on follower', within: 240 },
  { name: 'the seed restarts again and again', story: 'blocks 10, off seed, blocks 2 miner, on seed, blocks 5, off seed, blocks 1 miner, on seed, wait 3, off seed, blocks 8 miner, on seed' },
  { name: 'the power fails while a node catches up', lines: { follower: [60, 25] }, story: 'blocks 10, off follower, blocks 400, on follower, wait 6, off follower, wait 2, on follower, wait 4, off follower, on follower' },
  { name: 'the miner stops right after a lost block', homes: { miner: 1, second: 1, follower: 0 }, story: 'blocks 10, cut miner, blocks 3 miner, off miner, mend miner, blocks 5, on miner' },
  { name: 'two miners, and the seed is away for 60 blocks', homes: { miner: 1, second: 1, follower: 0 }, story: 'blocks 10, off seed, blocks 60 miner, on seed', within: 240 },
  { name: 'everybody is at home, on bad lines, in a storm', homes: { miner: 2, second: 1, a: 0, b: 0, c: 0 }, line: [80, 40], block: 3000, story: 'blocks 10, storm 240', within: 300 },
  { name: 'the miner sits behind a bad line and was alone for 60 blocks', seen: '21.12.2026, first run of this suite', lines: { miner: [60, 40] }, block: 2500, story: 'blocks 5, cut miner, blocks 60 miner, mend miner', within: 120 },
];

const args = process.argv.slice(2), option = (n) => { const i = args.indexOf('--' + n); return i < 0 ? undefined : args[i + 1]; };
const NAME = 'jjnet' + (process.platform === 'win32' ? '.exe' : ''), OLD = option('old');
const EXE = resolve(OLD || process.env.JJNET || join(dirname(fileURLToPath(import.meta.url)), '..', '..', 'target', 'release', NAME));
const SEED = Number(option('seed') ?? Math.floor(Math.random() * 1e9)), FIRST = 8300;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** a chance that can be repeated (mulberry32) */
const chance = (a) => () => { a = (a + 0x6D2B79F5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };

class World {
  constructor(s, number) {
    Object.assign(this, { ...DAY, ...s });
    this.random = chance(SEED + number);
    this.temp = mkdtempSync(join(tmpdir(), 'jj-bad-day-'));
    this.names = ['seed', ...Object.keys(this.homes)];
    this.port = new Map(this.names.map((n, i) => [n, FIRST + i]));
    this.down = new Set();             // lines that are cut
    this.running = new Map();
    this.logs = new Map(this.names.map((n) => [n, '']));
    this.broken = 0;
    const RATE = 4000, shares = Object.values(this.homes).reduce((a, b) => a + b, 0);
    this.rate = (n) => RATE * this.homes[n] / shares;
    this.rules = JSON.stringify({ network: 'bad-day', networkSigHeight: 1, difficulty: 8, timedHeight: 1, blockTime: this.block, window: 20, initialWork: Math.round(RATE * this.block / 1000), feeHeight: 1, strictBlockHeight: 1 });
    this.ways = Object.keys(this.homes).map((n, i) => this.lineOf(n, FIRST + 50 + i));
  }
  /** the way of one home to the seed */
  lineOf(name, port) {
    const [delay, breaks] = this.lines[name] ?? this.line, open = new Set();
    const server = net.createServer((a) => {
      a.on('error', () => {});
      if (this.down.has(name)) return a.destroy();
      if (this.random() * 1000 < breaks) { this.broken++; return setTimeout(() => a.destroy(), delay); }
      const b = net.connect(this.port.get('seed'), '127.0.0.1');
      open.add(a); open.add(b);
      for (const [from, to] of [[a, b], [b, a]]) {
        from.on('data', (d) => setTimeout(() => { if (!to.destroyed) to.write(d); }, delay));
        from.on('end', () => setTimeout(() => to.end(), delay));
        from.on('error', () => {});
        from.on('close', () => { open.delete(from); setTimeout(() => to.destroy(), delay + 50); });
      }
    }).listen(port, '127.0.0.1');
    return { name, port, close: () => server.close(), drop: () => { for (const x of open) x.destroy(); } };
  }
  on(name) {
    if (this.running.has(name)) return;
    const d = join(this.temp, name), i = this.names.indexOf(name), home = name !== 'seed';
    mkdirSync(d, { recursive: true });
    writeFileSync(join(d, 'rules.json'), this.rules);
    const mines = home && this.homes[name] > 0;
    const a = ['node', '--port', String(this.port.get(name)), '--name', name, '--data', d, ...(mines ? ['--mine', '1', '--rate', String(this.rate(name))] : ['--mine', '0'])];
    if (home) a.push('--peers', 'http://127.0.0.1:' + this.ways[i - 1].port, '--address', 'http://127.0.0.1:' + (10 + i));
    const p = spawn(EXE, a);
    const log = (x) => this.logs.set(name, (this.logs.get(name) + x).slice(-20000));
    p.stdout.on('data', log); p.stderr.on('data', log);
    p.gone = new Promise((r) => p.on('exit', r));
    this.running.set(name, p);
  }
  async off(name) { const p = this.running.get(name); if (!p) return; this.running.delete(name); p.kill('SIGKILL'); await p.gone; }
  cut(name) { this.down.add(name); this.ways.find((l) => l.name === name)?.drop(); }
  mend(name) { this.down.delete(name); }
  async get(name, path) { try { const r = await fetch(`http://127.0.0.1:${this.port.get(name)}${path}`, { signal: AbortSignal.timeout(8000) }); return r.ok ? await r.json() : null; } catch { return null; } }
  async height(name) { return (await this.get(name, '/tip'))?.yukseklik ?? -1; }
  async top(name) { return name ? this.height(name) : Math.max(...await Promise.all([...this.running.keys()].map((n) => this.height(n)))); }
  /** the hash of the block at `height` on the chain of a node; null if it is not that far */
  async hashAt(name, height) {
    let at = (await this.get(name, '/tip'))?.tepe;
    while (at) {
      const run = await this.get(name, '/blocks/' + at);
      if (!run?.length || run[0].yukseklik < height) return null;
      const b = run.find((x) => x.yukseklik === height);
      if (b) return b.hash;
      at = run[run.length - 1].onceki;
    }
    return null;
  }
  async storm(seconds) {
    const homes = Object.keys(this.homes), pick = (l) => l[Math.floor(this.random() * l.length)], pending = [];
    for (const end = Date.now() + seconds * 1000; Date.now() < end;) {
      const who = pick(homes), long = 1000 + this.random() * 15000;
      if (this.random() < 0.7) { this.cut(who); pending.push(sleep(long).then(() => this.mend(who))); }
      else if (this.random() < 0.7) { await this.off(who); pending.push(sleep(long).then(() => this.on(who))); }
      else { await this.off('seed'); pending.push(sleep(long / 2).then(() => this.on('seed'))); }
      await sleep(500 + this.random() * 5000);
    }
    await Promise.all(pending);
  }
  async tell(story) {
    for (const step of story.split(',').map((x) => x.trim().split(/\s+/))) {
      const [word, a, b] = step, who = a === 'homes' ? Object.keys(this.homes) : [a];
      if (['cut', 'mend', 'off', 'on'].includes(word)) { for (const n of who) { if (!this.names.includes(n) || (n === 'seed' && ['cut', 'mend'].includes(word))) throw new Error('nobody to ' + step.join(' ')); await this[word](n); } }
      else if (word === 'blocks') {
        const from = Math.max(0, await this.top(b)), n = Number(a);
        if (!await waitUntil(async () => await this.top(b) >= from + n, { most: 60 + 5 * n * this.block / 1000 })) throw new Error('no blocks: ' + step.join(' '));
      } else if (word === 'wait') await sleep(Number(a) * 1000);
      else if (word === 'storm') await this.storm(Number(a));
      else throw new Error('unknown word: ' + word);
    }
  }
  /** Everything is up. Seconds until every node has the same block at the height that the highest one has now; null: not in time. Mining goes on. */
  async meet() {
    const begun = Date.now(), height = await this.top();
    let seen = [];
    const met = await waitUntil(async () => { seen = await Promise.all(this.names.map((n) => this.hashAt(n, height))); return seen.every((h) => h && h === seen[0]); }, { most: this.within });
    return { met, seconds: Math.round((Date.now() - begun) / 1000), height };
  }
  async end() {
    for (const n of [...this.running.keys()]) await this.off(n);
    for (const l of this.ways) { l.drop(); l.close(); }
    try { rmSync(this.temp, { recursive: true, force: true }); } catch { /* a file may still be open on Windows */ }
  }
}

const list = SCENARIOS.map((s, i) => ({ ...s, number: i })).filter((s) => (!OLD || s.since) && (!option('only') || s.name.includes(option('only'))));
console.log(`${list.length} scenarios, chance ${SEED}${OLD ? ', with a program from before the fixes: none of them may end well' : ''}`);
let failed = 0;
for (const s of list) {
  const w = new World(s, s.number);
  let line;
  try {
    for (const n of w.names) w.on(n);
    if (!await waitUntil(async () => (await Promise.all(w.names.map((n) => w.height(n)))).every((h) => h >= 3), { most: 90 })) throw new Error('the nodes did not come together at the start');
    await w.tell(s.story);
    w.down.clear();
    for (const n of w.names) w.on(n);
    await waitUntil(async () => (await Promise.all(w.names.map((n) => w.get(n, '/tip')))).every(Boolean), { most: 60 });
    const r = await w.meet(), good = OLD ? !r.met : r.met;
    if (!good) failed++;
    line = `${good ? 'ok    ' : 'FAIL  '} ${s.name}: ${r.met ? `one chain after ${r.seconds} s` : `NOT on one chain after ${r.seconds} s`} (height ${r.height}, ${w.names.length} nodes, ${w.broken} connections broken)`;
    if (!good) line += '\n' + (await Promise.all(w.names.map(async (n) => `         ${n}: height ${await w.height(n)}, warnings ${JSON.stringify((await w.get(n, '/status'))?.peerWarnings ?? [])}\n           ${w.logs.get(n).trim().split('\n').slice(-4).join('\n           ')}`))).join('\n');
  } catch (e) { failed++; line = `FAIL   ${s.name}: ${e.message}`; }
  console.log(line);
  await w.end();
}
console.log(`\n${list.length - failed} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

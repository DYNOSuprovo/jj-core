// Rust supervisor (jjnet supervisor): temporary data folder, its own port (7879), test jobs. Never touches a running supervisor (7899) or live data.
// Usage: node tests/e2e/supervisor-test.mjs [--heartbeat]      (--heartbeat: also waits for a job that stops answering to be restarted, about 4.5 minutes)
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync, readFileSync, existsSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url)), ROOT = join(HERE, '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const data = mkdtempSync(join(tmpdir(), 'jj-supervisor-test-')), env = { ...process.env, JJ_DATA: data };
let ok = 0, failed = 0;
const check = (name, condition, detail = '') => { if (condition) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (detail ? '  -> ' + detail : '')); } };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (condition, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await condition()) return true; await sleep(400); } return false; };
const get = async (url) => { try { const r = await fetch(url, { signal: AbortSignal.timeout(3000) }); return r.ok ? await r.json() : null; } catch { return null; } };
const command = (...a) => { const r = spawnSync(JJNET, ['supervisor', ...a], { env, encoding: 'utf8', timeout: 90000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };
const pidOf = (output, name) => Number((output.match(new RegExp(name + ': running \\(process (\\d+)')) || [])[1] || 0);
const startsOf = (output, name) => Number((output.match(new RegExp(name + ': .* started (\\d+) times')) || [])[1] || 0);

// bekci.json is the supervisor's config file; its name and keys (kapi, yedek, isler, ad, komut, arg, kayit, bekle, nabiz) and the
// placeholders "@jjag" (this program) and "@veri" (the data dir) are an on-disk format and stay as they are.
writeFileSync(join(data, 'bekci.json'), JSON.stringify({ kapi: 7879, yedek: true, isler: [
  { ad: 'sleeper', komut: process.execPath, arg: ['-e', 'console.log("sleeper up"); setInterval(() => {}, 1000)'], kayit: 'sleeper.txt', bekle: 1, nabiz: 'http://127.0.0.1:7870/tip' },      // nothing listens at the heartbeat address: a job that does not answer
  { ad: 'node', komut: '@jjag', arg: ['node', '--port', '7876', '--name', 'supervisor-test', '--data', '@veri' + sep + 'node', '--mine', '0', '--difficulty', '8'], kayit: 'miner.txt', bekle: 1, nabiz: 'http://127.0.0.1:7876/tip' },
] }));
// a fake chain folder to back up: a half-written last line, one site file; 8 old backup folders
mkdirSync(join(data, 'zincir', 'dosya', 'ab'), { recursive: true });
writeFileSync(join(data, 'zincir', 'zincir.jsonl'), '{"yukseklik":1}\n{"yukseklik":2}\n{"yukseklik":3,"yar');
writeFileSync(join(data, 'zincir', 'rules.json'), '{}'); writeFileSync(join(data, 'zincir', 'dosya', 'ab', 'page.bin'), 'site file');
for (let g = 1; g <= 8; g++) mkdirSync(join(data, 'yedek', `2020-01-0${g}`), { recursive: true });
mkdirSync(join(data, 'yedek', 'before-upgrade-2020-01-15'), { recursive: true });       // a folder not named as a date must not be deleted

const supervisor = spawn(JJNET, ['supervisor'], { env, stdio: 'ignore' });
let exited = null; supervisor.on('exit', (code) => { exited = code; });
try {
  check('the supervisor started and launched both jobs', await until(() => { const s = command('status').output; return pidOf(s, 'sleeper') > 0 && pidOf(s, 'node') > 0; }, 20000), command('status').output);
  check('the node it launched answers (the same program\'s "node" command; "@veri" was filled in)', await until(async () => !!(await get('http://127.0.0.1:7876/tip')), 20000) && existsSync(join(data, 'node')));
  const second = spawnSync(JJNET, ['supervisor'], { env, encoding: 'utf8', timeout: 15000 });
  check('a second supervisor exited without starting (one is already running on the same port)', second.status === 0 && startsOf(command('status').output, 'node') === 1, 'code ' + second.status);
  const st1 = command('status').output, pid1 = pidOf(st1, 'sleeper'), node1 = pidOf(st1, 'node');
  process.kill(pid1);
  check('the job that exited was restarted (with a new process id), the other job was left alone', await until(() => { const s = command('status').output, p = pidOf(s, 'sleeper'); return p > 0 && p !== pid1 && startsOf(s, 'sleeper') === 2 && pidOf(s, 'node') === node1; }, 20000), command('status').output);
  check('the job\'s output is appended to its own log file', await until(() => (readFileSync(join(data, 'sleeper.txt'), 'utf8').match(/sleeper up/g) || []).length === 2, 10000));      // the restarted job may not have printed yet
  const bk = command('backup').output, day = new Date().toLocaleDateString('sv-SE'), target = join(data, 'yedek', day);
  check('backup taken: chain, rules and site files in today\'s folder', /backup taken/.test(bk) && existsSync(join(target, 'rules.json')) && readFileSync(join(target, 'dosya', 'ab', 'page.bin'), 'utf8') === 'site file', bk);
  check('the half-written last line was dropped from the backed-up chain; the original file is unchanged', readFileSync(join(target, 'zincir.jsonl'), 'utf8') === '{"yukseklik":1}\n{"yukseklik":2}\n' && readFileSync(join(data, 'zincir', 'zincir.jsonl'), 'utf8').endsWith('"yar'));
  const left = readdirSync(join(data, 'yedek')).sort();
  check('of the old backups the last 7 days remain; the folder not named as a date was left alone', left.filter((x) => /^\d{4}-\d{2}-\d{2}$/.test(x)).length === 7 && !left.includes('2020-01-01') && !left.includes('2020-01-02') && left.includes('2020-01-03') && left.includes(day) && left.includes('before-upgrade-2020-01-15'), left.join(' '));
  if (process.argv.includes('--heartbeat')) {
    console.log('heartbeat (about 4.5 minutes)');
    const before = startsOf(command('status').output, 'sleeper');
    const done = await until(() => /sleeper did not answer 3 times, restarting/.test(readFileSync(join(data, 'bekci.txt'), 'utf8')) && startsOf(command('status').output, 'sleeper') === before + 1, 330000);
    check('a job that is up but does not answer was killed and restarted after 3 checks; the answering node was left alone', done && startsOf(command('status').output, 'node') === 1, command('status').output);
  }
  const last = command('status').output, pids = [pidOf(last, 'sleeper'), pidOf(last, 'node')];
  const sp = command('stop');
  check('"stop": the supervisor exited, and so did the jobs it started', /supervisor stopping/.test(sp.output) && await until(async () => exited !== null && !pids.some(alive) && !(await get('http://127.0.0.1:7876/tip')), 15000), `${sp.output.trim()} · exited ${exited} · ${pids.map(alive)}`);
  check('"status" while the supervisor is down: not running', command('status').code === 1 && /supervisor not running/.test(command('status').output));
  const log = readFileSync(join(data, 'bekci.txt'), 'utf8');
  check('supervisor log: started, jobs started, a job exited, backup, stopping', /supervisor started/.test(log) && /sleeper started, process/.test(log) && /sleeper exited/.test(log) && /backup taken/.test(log) && /stopping/.test(log), log.slice(-300));
} finally {
  if (exited === null) { command('stop'); await sleep(2000); try { supervisor.kill(); } catch {} }
  await sleep(500);
  try { rmSync(data, { recursive: true, force: true }); } catch {}
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

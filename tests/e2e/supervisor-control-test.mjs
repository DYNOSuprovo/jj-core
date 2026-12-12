// Supervisor control port security: a web page must not be able to stop the supervisor (and with it the node) or start
// backups. The supervisor runs from a temporary data folder on its own port (7693) with one harmless job; it never
// touches a running supervisor or live data.
// Checked: GET /stop and GET /backup (what an <img> or a link can send) are refused; a cross-site POST (it carries
// Origin and Referer) is refused; a POST without the control key (written by the supervisor into the data directory) is refused; the supervisor keeps running after all of them; `jjnet supervisor stop` still works.
// Usage: node tests/e2e/supervisor-control-test.mjs
import { spawn, spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync, existsSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const JJNET = join(ROOT, 'target', 'release', 'jjnet' + (process.platform === 'win32' ? '.exe' : ''));
const PORT = 7693, URL = 'http://127.0.0.1:' + PORT;
const data = mkdtempSync(join(tmpdir(), 'jj-supervisor-control-')), env = { ...process.env, JJ_DATA: data };
let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
const until = async (cond, ms) => { const t = Date.now(); while (Date.now() - t < ms) { if (await cond()) return true; await sleep(300); } return false; };
const command = (...a) => { const r = spawnSync(JJNET, ['supervisor', ...a], { env, encoding: 'utf8', timeout: 60000 }); return { code: r.status, output: (r.stdout || '') + (r.stderr || '') }; };
const running = () => /sleeper: running/.test(command('status').output);
const hit = async (method, path, headers = {}, body) => { try { const r = await fetch(URL + path, { method, headers, body, signal: AbortSignal.timeout(4000) }); return r.status; } catch { return 0; } };
const backups = () => existsSync(join(data, 'yedek')) ? readdirSync(join(data, 'yedek')).length : 0;

// bekci.json: the supervisor's config file (an on-disk format; keys are fixed protocol names, see src/wire.rs)
writeFileSync(join(data, 'bekci.json'), JSON.stringify({ kapi: PORT, yedek: false, isler: [
  { ad: 'sleeper', komut: process.execPath, arg: ['-e', 'setInterval(() => {}, 1000)'], kayit: 'sleeper.txt', bekle: 1 },
] }));
const supervisor = spawn(JJNET, ['supervisor'], { env, stdio: 'ignore' });
let exited = null; supervisor.on('exit', (code) => { exited = code; });
try {
  check('the supervisor started', await until(running, 20000));
  const before = backups();

  const getStop = await hit('GET', '/stop');
  await sleep(2500);
  check('GET /stop (what an <img> or a link sends) is refused and the supervisor keeps running', getStop === 403 && exited === null && running(), 'status ' + getStop);

  const getBackup = await hit('GET', '/backup');
  await sleep(500);
  check('GET /backup is refused and writes no backup', getBackup === 403 && backups() === before, 'status ' + getBackup);

  const page = { 'content-type': 'text/plain', origin: 'http://attacker.example', referer: 'http://attacker.example/x.html' };
  const postStop = await hit('POST', '/stop', page, 'x');
  const postBackup = await hit('POST', '/backup', page, 'x');
  await sleep(2500);
  check('a cross-site POST to /stop or /backup (Origin + Referer) is refused; still running, no backup', postStop === 403 && postBackup === 403 && exited === null && running() && backups() === before, JSON.stringify([postStop, postBackup]));

  const originOnly = await hit('POST', '/stop', { 'content-type': 'text/plain', origin: 'null' }, 'x');
  await sleep(2500);
  check('Origin "null" alone (a sandboxed page) is refused too', originOnly === 403 && exited === null && running(), 'status ' + originOnly);

  const noKey = await hit('POST', '/stop', { 'content-type': 'application/json' }, '{}');
  const wrongKey = await hit('POST', '/stop?key=00', { 'content-type': 'application/json' }, '{}');
  await sleep(2500);
  check('a POST without the control key (or with a wrong one) is refused too', noKey === 403 && wrongKey === 403 && exited === null && running(), JSON.stringify([noKey, wrongKey]));

  const status = await hit('GET', '/status');
  check('GET /status still answers', status === 200);

  const stop = command('stop');
  check('`jjnet supervisor stop` still stops it', /supervisor stopping/.test(stop.output) && await until(() => exited !== null, 15000), stop.output);
} finally {
  if (exited === null) supervisor.kill();
  await sleep(700);
  try { rmSync(data, { recursive: true, force: true }); } catch {}
  console.log(`\n${ok} ok, ${failed} failed`);
  process.exit(failed ? 1 : 0);
}

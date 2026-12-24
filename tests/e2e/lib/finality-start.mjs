// Switches a running test network to finality v2 the way a real one is switched: the rules name a block S that is already on the
// chain (finalityV2Start) and a future height H (finalityV2Height, and strictBlockHeight with it). Every node is stopped, gets the keys in its rules.json and starts again.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * ports: every node; members: the nodes that must be candidates at S; get(url) -> JSON or null; url(port); dataDir(port);
 * stop(ports), start(port). `ahead`: H is this many blocks above the highest tip at the switch. Returns { H, S: { height, hash } } or null.
 */
export async function pinFinalityStart({ ports, members, get, url, dataDir, stop, start, ahead = 15, seconds = 90 }) {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const status = () => Promise.all(members.map((p) => get(url(p) + '/status')));
  const scored = (l) => l.every((s) => s && l.every((x) => x && (s.puan?.mesaj?.[x.adres] ?? 0) >= 0.6));
  const until = async (f, s) => { for (let i = 0; i < s * 2; i++) { if (await f()) return true; await sleep(500); } return false; };
  let st = [];
  if (!await until(async () => { st = await status(); return scored(st); }, seconds)) return null;
  // S: the block at the height where every member was a candidate, once it is at least 5 blocks deep and on every node's chain
  const at = Math.max(...st.map((s) => s.yukseklik));
  const ancestor = async (port, height) => {
    let h = (await get(url(port) + '/tip'))?.tepe;
    for (let i = 0; h && i < 500; i++) { const b = await get(`${url(port)}/block/${h}`); if (!b || b.yukseklik < height) return null; if (b.yukseklik === height) return h; h = b.onceki; }
    return null;
  };
  let hash = null;
  const agreed = await until(async () => {
    st = await status();
    if (!st.every((s) => s && s.yukseklik >= at + 5)) return false;
    const l = await Promise.all(members.map((p) => ancestor(p, at)));
    hash = l[0];
    return !!hash && l.every((x) => x === hash);
  }, seconds);
  if (!agreed) return null;
  const H = Math.max(...st.map((s) => s.yukseklik)) + ahead;
  await stop(ports);
  for (const p of ports) {
    const f = join(dataDir(p), 'rules.json');
    // a network with a name has the strict form from block 1 already
    const rules = JSON.parse(readFileSync(f, 'utf8'));
    writeFileSync(f, JSON.stringify({ ...rules, strictBlockHeight: rules.strictBlockHeight || H, finalityV2Height: H, finalityV2Start: { height: at, hash } }));
  }
  for (const p of ports) start(p);
  return await until(async () => (await Promise.all(ports.map((p) => get(url(p) + '/status')))).every(Boolean), 30) ? { H, S: { height: at, hash } } : null;
}

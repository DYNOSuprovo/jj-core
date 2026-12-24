// Ports for nodes of a suite, chosen when it starts. A fixed one can belong to somebody: a suite with port 7951 once talked to its user's own node.
import { createServer } from 'node:net';

const take = (port) => new Promise((done) => { const s = createServer(); s.once('error', () => done(null)); s.listen(port, '127.0.0.1', () => done(s)); });

/** `n` ports at which nobody listens, now. A node opens its sites ten ports higher, so that one is free too, and no two nodes meet there. */
export async function freePorts(n) {
  const ports = [], held = [];
  while (ports.length < n) {
    const node = await take(0);
    if (!node) throw new Error('no free port');
    held.push(node);          // kept until the end, or the system may give the same one again
    const port = node.address().port, sites = port + 10 < 65536 ? await take(port + 10) : null;
    if (sites) { held.push(sites); ports.push(port); }
  }
  await Promise.all(held.map((s) => new Promise((done) => s.close(done))));
  return ports;
}

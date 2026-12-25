// Ports for the nodes of a suite, chosen when it starts, and a start that is noticed when it fails. A fixed port can belong to somebody: a suite with port 7951
// once talked to its user's own node, because its own could not start and the other one answered.
import { createServer } from 'node:net';
import { randomInt } from 'node:crypto';

const take = (port) => new Promise((done) => { const s = createServer(); s.once('error', () => done(null)); s.listen(port, '127.0.0.1', () => done(s)); });

/** `n` ports at which nobody listens now. A node opens its sites ten ports higher, so that one is free too, and no two nodes meet there. They lie above those that
 *  the setup gives to users, and below those that a system gives to connections: one of these can be taken at any moment.
 *  Not 10080, for its sites neither: fetch and browsers refuse it */
export async function freePorts(n) {
  const ports = [], held = [];
  while (ports.length < n) {
    const port = randomInt(10100, 30000), node = await take(port);
    if (!node) continue;
    held.push(node);          // kept until the end, so that no two are the same
    const sites = await take(port + 10);
    if (sites) { held.push(sites); ports.push(port); }
  }
  await Promise.all(held.map((s) => new Promise((done) => s.close(done))));
  return ports;
}

/** waits until the node answers; an error if its program ended, by itself or by a signal, or if it says nothing for so long. 
 *  The port was free just before, so what answers is that node; if somebody took it meanwhile, this is not noticed here */
export async function started(program, port, answers, ms = 30000) {
  const ended = () => program.exitCode !== null || program.signalCode !== null, end = Date.now() + ms;
  while (!ended() && Date.now() < end) {
    if (await answers() && !ended()) return;
    await new Promise((c) => setTimeout(c, 300));
  }
  throw new Error(`the node at port ${port} did not start: ${ended() ? `it ended with ${program.exitCode ?? program.signalCode}` : `no answer in ${ms / 1000} s`}`);
}

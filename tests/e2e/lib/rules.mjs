// Joining a test network: a node takes no rules from a peer unchecked (src/rules.rs), so a joining node gets --rules-hash, read
// from the first node's /status as an operator would. Use: start(B, ['--peers', u(A), ...await joinArgs(u(A))])
const sleep = (ms) => new Promise((c) => setTimeout(c, ms));
export async function rulesHash(url, ms = 30000) {
  const t = Date.now();
  while (Date.now() - t < ms) {
    try { const r = await fetch(url + '/status', { signal: AbortSignal.timeout(4000) }); const h = r.ok ? (await r.json()).rulesHash : null; if (/^[0-9a-f]{64}$/.test(h || '')) return h; } catch {}
    await sleep(300);
  }
  throw new Error('no rulesHash from ' + url + '/status');
}
export const joinArgs = async (url) => ['--rules-hash', await rulesHash(url)];

// Waiting for something that depends on blocks. When the next block comes is chance: a fixed time is too short now and then, and a suite fails for nothing.
// tests/e2e_waits.rs refuses a height or a final that is expected to have grown after a fixed wait.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Waits until `done()` is true, but at least `least` seconds and at most `most`. `least` is for what must NOT happen meanwhile: it gives it the time to
 * happen, however fast the blocks come. Returns whether `done()` was true at the end.
 */
export async function waitUntil(done, { least = 0, most }) {
  const begun = Date.now(), passed = () => (Date.now() - begun) / 1000;
  await sleep(least * 1000);
  for (;;) {
    if (await done()) return true;
    if (passed() >= most) return false;
    await sleep(300);
  }
}

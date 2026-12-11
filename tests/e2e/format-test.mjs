// Malformed signature and address test: transactions and finality votes whose signature has junk appended, is written
// in upper case, or was made with another kind of key. All of them MUST be rejected. Runs against the in-memory
// reference chain (lib/protocol.mjs); the Rust core applies the same rules.
// Usage: node tests/e2e/format-test.mjs
import { generateKeyPairSync, sign as cryptoSign } from 'node:crypto';
import { ReferenceChain, wallet, transferTx, bindTx, nameTx, finalitySig, blockHash, workOk, workEnough, UNIT } from './lib/protocol.mjs';

let ok = 0, failed = 0;
const check = (name, cond, extra = '') => { if (cond) { ok++; console.log('  ok     ' + name); } else { failed++; console.log('  FAIL   ' + name + (extra ? '  -> ' + extra : '')); } };

for (const [label, options] of [['fee rule off', {}], ['fee rule on', { feeHeight: 1 }]]) {
  console.log(label);
  const a = wallet(), b = wallet(), m1 = wallet(), m2 = wallet(), m3 = wallet();
  const z = new ReferenceChain({ difficulty: 6, ...options, lockMembers: [m1.address, m2.address, m3.address] });
  for (let i = 0; i < 3; i++) z.accept(z.mine(a.address));
  const t = transferTx(a, b.address, UNIT, 100000, 0), attempt = (x) => z.addTx(x) ?? 'accepted';
  check('transfer with junk appended to the signature is rejected', attempt({ ...t, imza: t.imza + 'zz' }) === 'sig');
  check('transfer with one letter appended to the signature is rejected', attempt({ ...t, imza: t.imza + 'a' }) === 'sig');
  check('transfer with the signature in upper case is rejected', attempt({ ...t, imza: t.imza.toUpperCase() }) === 'sig');
  check('tx whose signature is not a string is rejected', attempt({ ...t, imza: 12 }) === 'sig' && attempt({ ...t, imza: null }) === 'sig' && attempt({ tur: 'para', gon: a.address, al: b.address, miktar: UNIT, ucret: 100000, sira: 0 }) === 'sig');
  const upper = { address: a.address.toUpperCase(), privateKey: a.privateKey }, junk = { address: a.address + 'zz', privateKey: a.privateKey }, mixed = { address: a.address.slice(0, 60) + a.address.slice(60).toUpperCase(), privateKey: a.privateKey };
  check('tx with the sender address in upper case is rejected', attempt(bindTx(upper, b.address, 0, !!options.feeHeight)) === 'sig');
  check('tx with junk appended to the sender address is rejected', attempt(bindTx(junk, b.address, 0, !!options.feeHeight)) === 'sig');
  check('tx with part of the sender address in upper case is rejected', attempt(nameTx(mixed, 'test-name', 0)) === 'sig');
  const k = generateKeyPairSync('ec', { namedCurve: 'prime256v1' }), ecAddress = k.publicKey.export({ type: 'spki', format: 'der' }).toString('hex');
  const body = { tur: 'isim', gon: ecAddress, isim: 'other-key', sira: 0 }, ec = { ...body, imza: cryptoSign(null, Buffer.from(JSON.stringify(body)), k.privateKey).toString('hex') };
  check('tx signed with another kind of key (P-256) is rejected', attempt(ec) === 'sig');
  check('a well-formed tx is still accepted', attempt(t) === 'accepted');
  // a block carrying a tx with a broken signature is rejected
  const cheat = new ReferenceChain({ difficulty: 6, ...options }); for (const h of z.path(z.tip).reverse()) cheat.accept(z.blocks.get(h));
  const base = cheat.mine(a.address);       // an empty block is built and the broken tx is put in by hand: the mining node cheats
  const forged = { ...base, txler: [{ ...t, imza: t.imza + 'zz' }], nonce: 0 }; delete forged.hash;
  for (;;) { const h = blockHash(forged); if (forged.is !== undefined ? workEnough(h, forged.is) : workOk(h, forged.zorluk)) { forged.hash = h; break; } forged.nonce++; }
  const verdict = z.accept(forged);
  check('block carrying a tx with a broken signature is rejected', verdict === 'tx-sig', String(verdict));
  // finality votes
  const last = z.tip, v1 = finalitySig(m1, last), v2 = finalitySig(m2, last), v3 = finalitySig(m3, last);
  check('a lock with one junk vote does not count (two of three members are not enough)', z.lock(last, [v1, { ...v2, imza: v2.imza + 'zz' }, { ...v3, imza: v3.imza.toUpperCase() }]) === false);
  check('three valid votes make the lock', z.lock(last, [v1, v2, v3]) === true && z.lockTip === last);
}
console.log(`\n${ok} ok, ${failed} failed`);
process.exit(failed ? 1 : 0);

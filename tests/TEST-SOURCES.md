# Where the tests come from

Several test files in this directory follow the kinds of tests that mature projects keep. We looked at **what** those projects
test and wrote JJ's own tests from scratch. No test code was copied. The only copied files are the published test vectors in
`vectors/`; see `vectors/README.md` for their source, commit and license.

| JJ test file | Inspired by | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `crypto_vectors.rs` | Project Wycheproof (C2SP/wycheproof); BIP39 vectors (trezor/python-mnemonic); SLIP-0010 spec; RFC 5869, RFC 7914, RFC 8032 | Ed25519 verification (including JJ's stricter rules), X25519 as used for mailboxes, AES-256-GCM as used for envelopes, mnemonic to seed, SLIP-0010 key derivation, HKDF, scrypt | Algorithms JJ does not use (ECDSA over other curves, RSA, ChaCha20) |
| `tx_rules.rs` | bitcoin/bitcoin `src/test` (transaction and amount checks, block subsidy) and `test/functional` (block validity) | Sequence replay and gaps, amount range and overflow, fee floor, balance never negative, supply invariant, reward and halving, tx format and size, a block with an invalid tx is rejected | Scripts, segwit, timelocks: JJ has no programmable spending conditions. UTXO: JJ uses accounts, so double spending is covered by sequence numbers. |
| `name_rules.rs` | namecoin/namecoin-core `test/functional/name_*` (registration, expiry, update, reorg) | Duplicate registration, renewal, expiry, name format, price, transfer authority, names across a reorg | Arbitrary values stored on a name: JJ names point to an address, a site and a mailbox |
| `bridge_rules.rs` | EIP-2 (low-S signatures); ed25519-dalek `verify_strict` notes on weak keys; ENS docs (registry, NameWrapper, base registrar expiry) | Name bridge reading rules without a network: majority of several endpoints, malformed replies are unknown (never "no such name"), expiry, tombstone and maximum record age, verified / unverified / suspended state, high-S EIP-191 and weak-key ed25519 signatures refused | Reading the networks themselves (covered by the mock-RPC suites `e2e/bridge-*.mjs`) |
| `rule_heights.rs` | Activation-height tests in bitcoin/bitcoin (BIP heights) and monero-project/monero (hard-fork heights) | Each `*Height` rule in `rules.json`: old behaviour one block before, new behaviour at the height | |

## Known gaps

These tests are marked `#[ignore = "known defect: ..."]`. Each one fails under `cargo test -- --ignored` until its issue is fixed.

- **No commit–reveal for names.** A miner who sees a name registration in the queue can register the same name first.
- **No consensus limit on transactions per block.** The honest miner stops at 200, but a block with more is accepted.

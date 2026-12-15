# Test vectors

## JJ's own: `spec/`

Vectors for [`docs/SPECIFICATION.md`](../../docs/SPECIFICATION.md), made by the code of this repository (`tests/spec_vectors.rs`), under the license of this repository. The test makes them again
at every run and compares. After an intended change of a rule: `JJ_WRITE_VECTORS=1 cargo test --release --test spec_vectors`, then read the diff. **A changed value is a changed consensus rule.**

All keys are throwaway keys with seeds that anybody can compute (`spec/keys.json`). No value comes from an existing chain.

| File in `spec/` | Content | Section |
|---|---|---|
| `keys.json` | names, seeds and addresses used in the other files | |
| `json.json` | compact form of JSON texts, which numbers are plain integers, and texts that are refused | 2.1, 2.2 |
| `signatures.json` | edge cases of ed25519 and of the address form | 2.5, 2.6 |
| `transactions.json` | signed text, signature and whole text for every kind of transaction | 2.3, 5 |
| `tx-checks.json` | single transactions against a small state, with the name of the error | 5 |
| `stamps.json` | what the work stamps of mail and messages cover (not consensus) | PROTOCOL.md |
| `names.json` | prices, least deposits, commitment hashes, grace, "free at the commitment" | 5.4 |
| `block-hash.json` | roots, hashed texts, hashes and sizes of blocks, with and without time and finality records; SHA-256 work | 3, 4.1 |
| `randomx.json` | input, key, RandomX hash and proof of work value in versions 1 and 2; seed heights | 4.3 |
| `difficulty.json` | required work over short chains | 4.4 |
| `scores.json` | scores after each result as the bits of the double; medians | 7 |
| `payouts.json` | reward by height; `odeme` for several nodes | 8 |
| `prober-records.json` | a record, its list digest and its result bytes | 7.4 |
| `finality.json` | vote texts and records, slashable pairs, epochs, ranks, changes of sets, majorities | 10, 15 |
| `bonds.json` | slashing arithmetic, end of the grace | 11 |
| `parameters.json` | all parameters with default and range | 12 |
| `rules.json` | rules files that are accepted or refused | 9 |
| `chain-*.json` | small complete chains, one per group of rules | all |

A chain file has `rules` (the rules file), `difficulty` (D), `root` and `steps`. Each step is a block given to the node, in this order, with `result` (`ok` or the name of the error) and, if it is valid, `tip` (the tip after it) and `state`
(the state after this block, which need not be the tip). `clock` is the network clock in ms; without it the rule for times ahead of the clock is not applied. `halted`: the halt rule (section 14) stops the node after this block; the tip stays. A valid step without `state` leaves it out only to keep the file small. In a state, scores are the 64 bits of a double as 16 hexadecimal digits, addresses
are written `@name` (`keys.json`), and empty parts are left out, except `excluded`, `setsOfLaterEpochs` and `bondsRequiredFrom` (`null`: not yet) inside `finality`. `setsOfLaterEpochs` has only sets that the next block can still use. `final` lists height, mark and the height of the block that decided it.

## Third-party

These files are copied unchanged from their upstream projects, which publish them for reuse.

| File | Source | Commit | License |
|---|---|---|---|
| `wycheproof_ed25519_test.json` | [C2SP/wycheproof](https://github.com/C2SP/wycheproof) `testvectors_v1/ed25519_test.json` | `c0cfeee0654850a5f407628a00381e6e685227cd` | Apache-2.0 (same as this repository) |
| `wycheproof_x25519_test.json` | C2SP/wycheproof `testvectors_v1/x25519_test.json` | same | Apache-2.0 |
| `wycheproof_aes_gcm_test.json` | C2SP/wycheproof `testvectors_v1/aes_gcm_test.json` | same | Apache-2.0 |
| `bip39_trezor_vectors.json` | [trezor/python-mnemonic](https://github.com/trezor/python-mnemonic) `vectors.json` | `b57a5ad77a981e743f4167ab2f7927a55c1e82a8` | MIT, see `LICENSE-python-mnemonic` |
| `noise_xx_25519_chachapoly_sha256.json` | the `Noise_XX_25519_ChaChaPoly_SHA256` entry of the cacophony vectors shipped in the snow 0.10.3 crate (`tests/vectors/cacophony.txt`), wrapped with a `source` note | crate release 0.10.3 | Apache-2.0 OR MIT (snow) |

They are used by `tests/crypto_vectors.rs`, and the Noise vector by `tests/p2p_noise.rs`.

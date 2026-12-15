# Third-party test vectors

These files are copied unchanged from their upstream projects, which publish them for reuse.

| File | Source | Commit | License |
|---|---|---|---|
| `wycheproof_ed25519_test.json` | [C2SP/wycheproof](https://github.com/C2SP/wycheproof) `testvectors_v1/ed25519_test.json` | `c0cfeee0654850a5f407628a00381e6e685227cd` | Apache-2.0 (same as this repository) |
| `wycheproof_x25519_test.json` | C2SP/wycheproof `testvectors_v1/x25519_test.json` | same | Apache-2.0 |
| `wycheproof_aes_gcm_test.json` | C2SP/wycheproof `testvectors_v1/aes_gcm_test.json` | same | Apache-2.0 |
| `bip39_trezor_vectors.json` | [trezor/python-mnemonic](https://github.com/trezor/python-mnemonic) `vectors.json` | `b57a5ad77a981e743f4167ab2f7927a55c1e82a8` | MIT, see `LICENSE-python-mnemonic` |
| `noise_xx_25519_chachapoly_sha256.json` | the `Noise_XX_25519_ChaChaPoly_SHA256` entry of the cacophony vectors shipped in the snow 0.10.3 crate (`tests/vectors/cacophony.txt`), wrapped with a `source` note | crate release 0.10.3 | Apache-2.0 OR MIT (snow) |

They are used by `tests/crypto_vectors.rs`, and the Noise vector by `tests/p2p_noise.rs`.

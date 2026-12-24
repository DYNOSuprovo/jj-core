# Dependencies added on purpose

Every dependency added to `Cargo.toml` for a design-gap change is listed here: name, exact version, license, why it is
needed, and what is known about its review status. Versions are pinned in `Cargo.toml` (`=x.y.z`) and by `Cargo.lock`.

## snow `=0.10.3`

- **License:** Apache-2.0 OR MIT.
- **Repository:** https://github.com/mcginty/snow. MSRV 1.87.
- **Why:** node-to-node encrypted and authenticated transport, see `src/p2p.rs` and PROTOCOL.md "Node-to-node transport (Noise)". We do not write our own handshake or AEAD framing.
- **Used for:** one pattern only, `Noise_XX_25519_ChaChaPoly_SHA256`. There is no negotiation; `src/p2p.rs` parses only that
  name.
- **Features:** `default-features = false`, then `std`, `use-curve25519`, `use-chacha20poly1305`, `use-sha2`,
  `use-getrandom`. No `ring` backend, and none of the experimental primitives (P-256, XChaCha, BLAKE3).
- **Crates this brings into the build:**
  - `chacha20poly1305` 0.11.0, `chacha20` 0.10.2, `poly1305` 0.9.1 (RustCrypto);
  - `curve25519-dalek` 5.1.0;
  - `sha2` 0.11.3;
  - `getrandom` 0.4.3;
  - their RustCrypto support crates.

  Cargo.lock also lists snow's optional dependencies (`ring`, `p256`, `blake2`, `blake3`), because a
  lockfile resolves every feature. They are not compiled with the feature set above.
- **Review status, as found on 2026-12-15:**
  - **Not stated as audited for the version we pin.** The README shipped inside the 0.10.3 crate says: "This library has not
    received any formal audit."
  - The current README on GitHub says snow "has received one security audit by Trail of Bits, finding only a few minor
    issues". It does not say which version was audited, and the release notes do not mention it.
  - Security releases: 0.9.5 (GHSA-7g9j-g5jg-3vv3, a decryption logic flaw in `TransportState`), 0.10.2
    (GHSA-hxgq-9wwm-g797) and 0.10.3 (GHSA-5396-6p4r-5hxg and GHSA-wgf2-rcv2-vhhr, low-severity correctness issues).
  - We make no audit claim for snow, nor for the primitive crates at these versions.
- **What we do about it:**
  - one fixed pattern and suite;
  - our own tests run the published Noise test vector for this suite (`tests/vectors/noise_xx_25519_chachapoly_sha256.json`,
    taken from the cacophony vectors shipped with snow 0.10.3) plus handshake, binding, framing and downgrade tests
    (`tests/p2p_noise.rs`);
  - a fuzz target for the frame and handshake parser (`fuzz/fuzz_targets/p2p_frames.rs`);
  - the identity binding, pinning and downgrade logic are ours, in `src/p2p.rs`;
  - watch the snow security advisories, and update deliberately: change the pin, re-run the vector test.
- **Alternative considered:** rustls (TLS 1.3, mutual authentication with self-signed Ed25519 certificates and a pinning
  verifier). There is an audit report in its repository, but it is much heavier (X.509, `ring` or `aws-lc-rs`). Not chosen;
  see the design note.

## libc `0.2` (0.2.191 in Cargo.lock), Unix only

- **License:** MIT OR Apache-2.0.
- **Repository:** https://github.com/rust-lang/libc.
- **Why:** the wallet turns the terminal echo off while a password or the 24 words are typed, and restores it when a signal ends the
  program. The standard library has no call for either.
- **Used for:** `src/hidden_input.rs` only: `tcgetattr`, `tcsetattr`, `sigaction`, `signal`, `raise`. Tests also use it to open a
  pseudo-terminal.
- **Crates this brings into the build:** none. It was already in Cargo.lock through other crates. It is not pinned with `=`, because
  those crates share the same version.
- **Review status:** declarations of the system's C library, maintained by the Rust project. We know of no formal audit.

## zeroize `=1.9.1`

- **License:** Apache-2.0 OR MIT.
- **Repository:** https://github.com/RustCrypto/utils (RustCrypto).
- **Why:** wipes the wallet's password, the 24 words, the seed and derived keys from memory once they are not needed (`src/wallet.rs`, `src/wallet_cli.rs`). A plain
  write of zeros can be left out by the compiler.
- **New in the build:** nothing. It was compiled already, as a dependency of `ed25519-dalek`, `x25519-dalek` and `aes-gcm`; the version is the one in `Cargo.lock`.
- **What it does not do:** copies that the compiler, a library or the operating system (swap file, crash dump) made are not reached.

## serde_core (version as in Cargo.lock)

- **License:** MIT OR Apache-2.0.
- **Repository:** https://github.com/serde-rs/serde.
- **Why:** `serde_json` keeps the last of two equal keys. `src/strict.rs` reads the same text through the same parser, but refuses a key that stands twice or is written with an escape: what a window
  showed must be what the wallet does.
- **New in the build:** nothing. It is what `serde_json` is built on; the version is the one in `Cargo.lock`.

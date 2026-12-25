# Contributing to jj-core

Thank you for your interest in contributing to `jj-core`!

## Build

From the repository root:

```bash
cargo build --release
```

The Rust compiler version is pinned in [`rust-toolchain.toml`](rust-toolchain.toml) and `rustup` fetches it automatically. For everything else required to build (such as the C/C++ compiler for RandomX), see the [Build](README.md#build) section of `README.md`.

## Tests

The main checks that CI runs on a pull request:

```bash
# Rust tests
cargo test --release

# A single integration test file
cargo test --release --test <name>

# Check fuzz targets (separate workspace; cargo test does not compile them)
cargo check --manifest-path fuzz/Cargo.toml --bins

# End-to-end suite (after a release build; Node.js 21.7+, no npm packages)
# Run one suite at a time because the local ports are fixed
node tests/e2e/format-test.mjs

# Recovery drill
node scripts/recovery-drill.mjs run --program target/release/jjnet
```

### What does not run on every pull request

Fuzzing, mutation testing, and the long finality checks run on a schedule rather than on every PR. See [`docs/LONG-RUNS.md`](docs/LONG-RUNS.md) for details.

## Habits of the project

- Comments and documents are in plain English. Some field names in the data are Turkish and stay as they are because existing data is signed over them; [`src/wire.rs`](src/wire.rs) and [`PROTOCOL.md`](PROTOCOL.md) explain each one. The names in the code of `picture/` are Turkish too; [`picture/README.md`](picture/README.md) has a word list.
- A change of behaviour comes with a test that fails without it.
- If a test follows an idea from another project, [`tests/TEST-SOURCES.md`](tests/TEST-SOURCES.md) names that project. Ideas are used; test code is not copied.
- An end-to-end script waits for a block with `waitUntil` ([`tests/e2e/lib/wait.mjs`](tests/e2e/lib/wait.mjs)), not with a fixed pause. [`tests/e2e_waits.rs`](tests/e2e_waits.rs) checks this.
- A change of the pinned compiler ([`rust-toolchain.toml`](rust-toolchain.toml)) is a pull request of its own.

## Documentation to read first

- [README.md](README.md) — overview, build, and test instructions
- [PROTOCOL.md](PROTOCOL.md) — protocol specification
- [THREAT_MODEL.md](THREAT_MODEL.md) — security assumptions and threat model
- [SECURITY.md](SECURITY.md) — private vulnerability reporting process (do **not** open public issues for security bugs)

## Pull request guidelines

1. Create a focused branch from `main`.
2. Keep changes minimal and scoped to a single issue.
3. Run the relevant checks above before opening a PR.
4. Add or update tests and docs for behavior changes.

# Contributing to jj-core

Thank you for your interest in contributing to `jj-core`!

## Build and test

From the repository root:

```bash
# Build
cargo build

# Run tests
cargo test
```

See the **Build** and **Tests** sections of [README.md](README.md) and `.github/workflows/ci.yml` for the full set of CI checks.

## Documentation to read first

- [README.md](README.md) — overview, build, and test instructions
- [PROTOCOL.md](PROTOCOL.md) — protocol specification
- [THREAT_MODEL.md](THREAT_MODEL.md) — security assumptions and threat model
- [SECURITY.md](SECURITY.md) — private vulnerability reporting process (do **not** open public issues for security bugs)

## Pull request guidelines

1. Create a focused branch from `main`.
2. Keep changes minimal and scoped to a single issue.
3. Ensure `cargo test` passes and matches CI checks before opening a PR.
4. Add or update tests and docs for behavior changes.

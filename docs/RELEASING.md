# Releasing

For maintainers; the last section is for everyone who downloads a release. Operators: [`UPGRADING.md`](UPGRADING.md).

A release is three files, `jjnet-<version>-linux-x86_64`, `jjnet-<version>-linux-aarch64` (64-bit ARM) and `jjnet-<version>-windows-x86_64.exe`, one `BUILD-INFO` file each (commit,
compiler, linker), `SHA256SUMS`, and `SHA256SUMS.sig`, a signature made by a maintainer outside GitHub.

**Without a good signature it is not a release**, wherever the files come from. The workflow makes unsigned drafts only. Until the release
key exists (see "Signing"; it does not yet), there can be no release, only drafts.

## What is reproducible

`scripts/repro-build.sh` builds an export of one commit twice, in two directories of different depth with two cargo homes, and
compares the SHA-256. It pins the compiler (`rust-toolchain.toml`), the crates (`Cargo.lock`) and the flags (paths remapped, symbols
stripped, no incremental build, one codegen unit). On Windows the linker writes a content hash instead of the time (`/Brepro`), and the C runtime is
linked in, so the program needs no Visual C++ runtime. `jjnet --version` shows the commit, so another commit always gives other bytes.

| Target | Two builds on one machine | Two different machines |
|---|---|---|
| Windows x86_64 | identical (checked 2026-12-15, Rust 1.94.1, MSVC 14.44.35207) | identical on two runners of GitHub (images of 2022 and 2025, both with MSVC 14.44.35207 and SDK 10.0.26100.0). With another MSVC the file is another one; the folder 14.44.35207 can hold different builds of it, and `BUILD-INFO` names the ones used |
| Linux x86_64 | identical (checked 2026-12-15) | identical on two runners of GitHub (hosts Ubuntu 22.04 and 24.04, both with the tools of an Ubuntu 24.04 container: gcc 13.3.0-6ubuntu2~24.04.2, binutils 2.42, glibc 2.39-0ubuntu8.13, OpenSSL 3.0.13). A change in the last digits of gcc and glibc gave another file |
| Linux aarch64 | identical (checked 2026-12-17) | identical on two runners of GitHub (hosts Ubuntu 22.04 and 24.04 on ARM, both with the same tools as above) |

**What went wrong before 2026-12-23:** now and then a Windows build differed from the others in 206 bytes, on the same machine and with the same tools
(jobs 158460892368 and 158560060382 of "Checks by hand"). Both files of the second case were kept. The instructions are the same; one constant of 40 bytes, the type
description of a Rust panic, lies in another place of the data, and the addresses that point there and the content hash follow. The compiler splits a crate into 16 parts
and works on them at the same time. Several parts use this constant and one keeps it: not always the same one. The script builds with one part per crate now
(`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`), so there is nothing to choose. When two builds differ all the same, the script names the sections and the libraries in which they
do, and with `--differ <dir>` it keeps both files; the workflows upload them.

So this is **not** yet a build that anyone can repeat anywhere, as Bitcoin Core has with Guix. RandomX is C and C++ code, and its
compiler and the linker come from the system. Until they are pinned too (a container image by digest for Linux, a fixed tools version
for Windows), a different hash on another machine proves nothing; compare the `BUILD-INFO` files first.

The Linux file is linked dynamically against glibc, libstdc++ and OpenSSL 3. Built on Ubuntu 24.04, it needs glibc 2.39
or newer; systems with an older glibc or with OpenSSL 1.1 have to build from source.

## Two machines

The comparison between the Linux file built by GitHub's runner and one built on our own computer. It shows whether the same tools give the same
bytes on different hardware, and it is the only check that does not trust GitHub's runner.

The workflow "Checks by hand" ([`LONG-RUNS.md`](LONG-RUNS.md)) compares two different runners of GitHub. It is the first half of this: other hardware and another host system, but still
GitHub's machines.

1. Run the workflow ("Maintainer steps", step 2). Download `jjnet-<version>-linux-x86_64` and `BUILD-INFO-linux-x86_64.txt` from the draft,
   or from the run's artifact `release-linux`, into a directory `theirs`.
2. Use Ubuntu 24.04, as the runner does: a machine, a container, or WSL (`wsl --install Ubuntu-24.04`). Another Ubuntu has another gcc and
   does not count. Install `build-essential pkg-config libssl-dev git`, and `rustup`, which fetches the pinned compiler.
3. In a clone made inside that system, not on a mounted Windows drive: `bash scripts/repro-build.sh --commit <the commit in BUILD-INFO> --out mine`.
4. `diff theirs/BUILD-INFO-linux-x86_64.txt mine/BUILD-INFO-linux-x86_64.txt`. If compiler, gcc, ld, glibc or OpenSSL differ, bring the packages to
   the same versions first; until then the hashes say nothing. If only the `sha256` line differs, the build is **not** reproducible: that is the result.
5. `sha256sum theirs/jjnet-* mine/jjnet-*`, and fill in the table, also when they differ.

| Date | Commit | Runner's SHA-256 | Local SHA-256 | Tools equal | Result |
|---|---|---|---|---|---|
| 2026-12-15 | run 49630790573 of "Checks by hand" | `e60ce445…5ae26` (Linux), `55075799…e16e` (Windows) | a second runner, not a computer of our own: the same | yes | identical |
| | | | | | **our own computer: not done yet** |

## Maintainer steps

1. **Version.** Raise `version` in `Cargo.toml` (and `Cargo.lock`) in a pull request. If the release changes consensus, the pull request
   says which rules keys it adds and that nothing changes without them. Merge; "CI" and "Windows" on `main` must be
   green: the second one runs the Rust tests on Windows and uses the finished file with the mouse, in both languages.
2. **Draft.** Actions, "Release (draft)", "Run workflow", on `main`, with that version. Or `gh workflow run release.yml -f version=0.2.0`.
   It runs all of CI, the Rust tests on Windows, builds each file twice, stops if two builds differ, uses the finished Windows file as its user would
   (`picture/clicks.py`, `tests/picture_trials.py`), and creates a **draft**. A draft has no
   tag and is visible to maintainers only.
3. **Your own build.** On your own computer: `bash scripts/repro-build.sh --commit <the commit in the draft> --out mine`. With the same tools as
   in `BUILD-INFO` the hash should be the one in `SHA256SUMS`. If the tools differ, so may the hash; write down which of the
   files you could confirm.
4. **Notes.** Complete the text of the draft: the changes, what operators must do, the rules hash of the network the release is for, and which
   hashes were confirmed outside GitHub.
5. **Check.** Download all files of the draft into an empty directory. `sha256sum -c SHA256SUMS` must say OK for each. Start
   `jjnet --version`: version and commit must be those of the draft.
6. **Sign** `SHA256SUMS` (next section), upload `SHA256SUMS.sig` to the draft, download it again and verify it as a user would (last section).
   No signature, no release: leave the draft unpublished or delete it.
7. **Publish** by hand. GitHub then creates the tag `v<version>` on the commit. Never replace a file of a published release: make a
   new version.

## Two roles for keys

| Role | Signs | In the program | Namespace |
|---|---|---|---|
| release key | `SHA256SUMS` of a release | `RELEASE_KEYS` | `jj-core-release` |
| checkpoint key | checkpoints of a network | `CHECKPOINT_KEYS` | `jj-checkpoint` |

Both lists are in `src/join.rs`, and **both are empty: there is no key yet.** A key has only the roles in whose lists it stands. A checkpoint signed with a key that is
only a release key is refused.

**The plan.** At first one plain Ed25519 key, kept offline, in both roles: its line then stands in both lists. If releases move to a hardware key later,
`RELEASE_KEYS` gets that key and checkpoints keep a plain offline key, because the program does not read the `sk-ssh-ed25519` signatures of hardware keys.

## Signing

The private key never touches GitHub: not as a secret, not in a workflow. Whoever controls the GitHub account, or an action we use,
can change a release file and `SHA256SUMS`, but not the signature.

Proposed tool: `ssh-keygen -Y`, because Windows 10 and later and nearly every Linux already have it.

Once, by the maintainer. **Not done yet: there is no release key, and none of the three places below exists or has a key.** A key
shown anywhere before this document says otherwise is not ours.

1. Make a key used for nothing else, on a computer that is kept offline, with a passphrase (a hardware key can follow later, see "Two roles for keys"):
   `ssh-keygen -t ed25519 -C jj-core-release -f jj-core-release`. Keep an offline copy of the private file.
2. Publish the public half, one line per maintainer (name, `namespaces="jj-core-release"`, key type, key), the same line in each place:
   - `docs/release-signers` in this repository (does not exist yet);
   - https://jj-chain.com/release-key.txt, which does not depend on the GitHub account (does not exist yet);
   - the profile README of the organisation on GitHub (does not have it yet).
3. A lost or leaked key is removed from all three places, and the next release says so. A release signed by the old key is not
   trusted from then on unless its hash was published elsewhere.

For each release, in the directory of step 5:

```
ssh-keygen -Y sign -f <path to the private key> -n jj-core-release SHA256SUMS
```

This writes `SHA256SUMS.sig`. If the key is on another computer, carry `SHA256SUMS` there and only the `.sig` back.

## A checkpoint and the list of networks

The program has a list of networks, `assets/networks.json`, and a list of keys whose checkpoints it accepts, `CHECKPOINT_KEYS` in
`src/join.rs`. **There is no public network and no checkpoint key.** The list names one test network, as planned; the second list is
empty. Do not put an example into either. The marks `test` and `startWithoutCheckpoint` of an entry: PROTOCOL.md, "Known networks and the entry checkpoint". A program without a key
accepts no checkpoint at all.

**Once there is a key.** Put its public line (`ssh-ed25519 AAAA...`) into the list of each role it has ("Two roles for keys"), in a pull request that also publishes it in
the three places above, with the namespaces it may sign: `namespaces="jj-core-release,jj-checkpoint"` for one key with both roles. A lost or leaked key is taken out in the next release; programs already
installed go on accepting it, so say so loudly.

**Making a checkpoint.**

1. Choose a block that is final and will stay so. With finality v2: `/confirmed?h=<height>` says `kilit`, not `recovery`. Without finality v2: at
   least `stateDepth` blocks (300 by default) below the tip, and final by the old rule if the network has it.
2. Read its hash from at least two nodes of different operators: `GET /block/<hash>` must give the same height on both, and both must follow that chain.
3. Write the text. Six lines, each ending in a line feed and not in carriage return and line feed, so use Linux or Git Bash:

   ```
   printf 'jj-checkpoint 1\nnetwork %s\nrules %s\nheight %s\nblock %s\ndate %s\n' <name> <rules hash> <height> <block hash> $(date -u +%F) > <name>.txt
   ```
4. Sign it. The namespace is not the one of `SHA256SUMS`, so neither signature can stand in for the other:

   ```
   ssh-keygen -Y sign -f <path to the private key> -n jj-checkpoint <name>.txt
   cat <name>.txt <name>.txt.sig > <name>.checkpoint
   ```
5. Try it: start a node in an empty directory with `--checkpoint-file <name>.checkpoint`. It must say `entry checkpoint <height>` and reach it.

**The entry.** One object in `networks`, in a pull request of its own:

```
{ "name": "<name>", "label": "<shown to people>", "state": "open", "rulesHash": "<64 hex>", "seeds": ["http://host:port"], "checkpoint": "<the checkpoint file as one JSON string>" }
```

- `name` is the network's name in its rules, if they have one. `state` is `open`, `planned` (cannot be joined yet) or `closed`.
- `node -p 'JSON.stringify(fs.readFileSync("<name>.checkpoint","utf8"))'` prints the file as a JSON string.
- `tests/join_rules.rs` reads the list and fails if it is malformed. That test says today that the list is empty; change it
  together with the list, `docs/JOINING.md` and the status sections.
- When the rules change, the hash changes: new entry, new checkpoint.

**With every release**, make a new checkpoint. A node warns when the one it uses is more than 30 days old, and says what to do: get a newer release or a newer checkpoint. An old one still counts: it stays
true, and refusing it would only push people towards starting without one. The higher of two always wins.

## The workflow

- `workflow_dispatch` only. The token is read-only, except in the last job, which creates the draft and runs no code from the repository.
- No build cache: a cache can be written by other workflow runs.
- It makes an unsigned draft and nothing else. It cannot sign, and it must never be given a key.
- In all workflows every action is pinned by its full commit hash, with the version in a comment, because a tag can be moved by its owner. To
  update one, read the hash from `https://api.github.com/repos/<owner>/<action>/git/ref/tags/<version>`; if its `type` is `tag` (an annotated
  tag), follow it to the commit. Change hash and comment together.

## Checking a download

Not possible yet: there is no release key (see "Signing"). Once there is, take `docs/release-signers` from a clone you already trust, compare it
with https://jj-chain.com/release-key.txt, and stop if they differ. Never take the key from the release page.

Linux:

```
ssh-keygen -Y verify -f release-signers -I <name> -n jj-core-release -s SHA256SUMS.sig < SHA256SUMS
sha256sum --ignore-missing -c SHA256SUMS
chmod +x jjnet-*-linux-x86_64 && ./jjnet-*-linux-x86_64 --version
```

Windows (`cmd`, because PowerShell has no `<`):

```
ssh-keygen -Y verify -f release-signers -I <name> -n jj-core-release -s SHA256SUMS.sig < SHA256SUMS
certutil -hashfile jjnet-<version>-windows-x86_64.exe SHA256
```

The first command must say `Good "jj-core-release" signature`. The hash of your file must be the one in `SHA256SUMS`. Without a good
signature it is not a release, and a matching hash only says that the download is complete. The Windows file has no Authenticode signature, so Windows may warn
about an unknown publisher.

To check the build itself, run `scripts/repro-build.sh --commit v<version>` with the tools listed in `BUILD-INFO` and compare.

# Long runs

Checks that take too long for every push run on GitHub Actions on a schedule, on `main`. They are not part of `ci.yml` and do not
block a pull request. All times are UTC; GitHub may start a scheduled run later. The minutes are estimates.

| Workflow | When | What | Runner minutes | Red means |
|---|---|---|---|---|
| `fuzz-nightly.yml` | daily 01:17 | every target in `fuzz/fuzz_targets`, 20 minutes each; the corpus is kept between runs | about 250 | a crash, a hang or a memory limit (or the build broke) |
| `long-e2e.yml` | daily 03:41 | the ignored sweeps of `tests/finality_sim.rs`, and `finality-v2-long-partition-test.mjs` (a partition longer than E on real nodes) | about 15 to 20 | a sweep or a check failed |
| `mutation-weekly.yml` | Sunday 04:23 | `cargo-mutants` on `src/chain.rs` and `src/finality.rs`, 6 of 48 shards; 8 weeks cover both files | about 250 | the tool or the unchanged tests failed; survivors never turn it red |

## Start a run by hand

Actions tab, pick the workflow, "Run workflow". Or:

```
gh workflow run fuzz-nightly.yml -f minutes=10
gh workflow run long-e2e.yml
gh workflow run mutation-weekly.yml -f group=3     # shards 18 to 23; without it, this week's group
```

GitHub turns schedules off in a public repository after 60 days without activity; turn them on again in the Actions tab.

## Where the results are

On the page of the run: the summary has the short result, "Artifacts" at the bottom the files.

- Fuzzing: `fuzz-crash-<target>`, the input that crashed (90 days). The corpus is in the Actions cache, `fuzz-corpus-<target>-...`.
- Mutation testing: `survived-mutants`, one line per change no test noticed; `mutants-shard-<n>` has the diffs (90 days).
- Long e2e: `simulator-sweeps-log` and `long-partition-log` (30 days); a failed partition run ends with the last log lines of every node.

## From a finding to an issue

Logs and artifacts of this repository are public. If a finding could be used against running nodes, do not open a public issue: report
it privately to the maintainers first.

1. Reproduce it.
   - Crash: put the input in `fuzz/artifacts/<target>/`, then `cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<file>` (Linux or WSL).
     `cargo +nightly fuzz tmin <target> <file>` makes it smaller.
   - Sweep: the failure names the seed; the same seed gives the same run.
   - Long partition: start `long-e2e.yml` again. If it fails only sometimes, say how often.
   - Survivor: read its diff. Some changes cannot alter the behaviour (equivalent mutants); those need no test.
2. Open an issue with the link to the run, the commit, the target, seed or mutant line, and what was expected. Artifacts expire, so
   attach the input or the log part.
3. Fix it together with a fixed test under `tests/` that fails before the fix: the crash input, the seed, or a case that catches the mutant.

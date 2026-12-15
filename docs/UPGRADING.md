# Upgrading a node

For operators. How releases are made and how to check a download: [`RELEASING.md`](RELEASING.md).

## Two things that are upgraded separately

- **The program.** `/status` `version` is the version number, for everyone to see. `jjnet --version` and the start log also give the commit and
  the kind of build, which only you can see: `(commit ...)` is a release build; "built in a working tree" is an ordinary build in a git
  checkout, and local changes are not detected; "without git metadata" means that the commit is unknown. A build from source made between
  two releases shows the number of the last one, so the number alone does not prove a release. A new program on the old rules file follows the old rules.
- **The rules file**, `rules.json` in the data directory, named by its hash: the start log and `/status` `rulesHash`. The program version is not in it
  and does not change it. A rule with a height in the future does nothing until the chain gets there.

`/status` `peerVersionClaims` lists what this node's peers say they run (a version number; `null`: the peer stated none, or something that
is not one, so it probably runs a release from before this field). **It is a claim.** Any node can answer anything. Use it to find whom to call, not as proof.

## Every upgrade

1. Read the release notes, download, and check signature and hash (RELEASING.md). No good signature: not a release, do not install it.
2. Stop the node: `jjnet supervisor stop`, or stop the process. Wait until it is gone.
3. **Back up the data directory** (next section) while the node is stopped.
4. `node scripts/recovery-drill.mjs check <data directory>`. If the chain file is damaged, repair that first (below).
5. Keep the old program file; put the new one in its place. If the notes bring a new rules file, replace `rules.json` too.
6. Start it, and pass `--rules-hash <hash from the notes>` at least this once: with another file the node does not start.
7. Check the commit in the start log against the release notes, and `/status`: `version`, `rulesHash`, `yukseklik` grows, `peerWarnings` is absent. `adres` is the same as before.

Upgrade one node at a time. If you run several finality members, wait until one votes again before you stop the next.

## Backup

With the node stopped, copy from the data directory:

| File | What you lose without it |
|---|---|
| `kimlik.json` | the node's identity: membership, scores, a bond. **Secret** |
| `oy-kaydi.jsonl` | the vote log: the knowledge of which finality votes this identity signed |
| `rules.json` | the rules; without them the node does not know its network |
| `zincir.jsonl`, `kilit.json` | the chain and the last finality proof; peers have the chain |
| `hizmet.jsonl`, `zarflar.jsonl`, `dosya/` | sites, mailboxes, mail, messages, files |
| `noise-key.json`, `peer-ids.json` | the transport key and pinned peers |

The keystore (`cuzdan.json`) is not in this directory. Its 24 words are its backup.

**The supervisor's daily backup does not have the vote log** (nor `zarflar.jsonl`, `noise-key.json` and `peer-ids.json`) in this version; a
change that adds the vote log is prepared. Until then, copy `oy-kaydi.jsonl` yourself.

### Restoring a member node

Copying a backup back is safe for the chain and **not safe for finality votes**. Votes signed after the backup are not in its log. If
the node signs another vote for the same height, or one that surrounds a forgotten one, the two votes together are evidence, and with a
bond half of it is lost. In this version nothing stops the node from doing that. It adds its own votes found in the blocks it has at the
start, but not those in blocks it downloads later.

- If the disk still has the newest `oy-kaydi.jsonl`, use that file, not the one of the backup. Two copies: take the longer one.
- Never start a member with the log deleted, and never run one identity in two places.
- Otherwise start the restored node with `--finality 0` and leave it so, or give the node a new identity.
- **Why a restored node may stay silent for a while.** The prepared change makes the node notice an old or missing log and withhold its votes
  until a justified block is more than 2E (`finalityEpochBlocks`) above everything it may have voted for, which takes at least 2E blocks: about
  a day with the default values. Such a vote cannot conflict with a forgotten one. Silence is then correct. A quiet member leaves the set for
  inactivity and returns by voting. With three members, one silent one already stops finality, because at least three are needed.

## Rules changes and future heights

A new consensus rule is in the program first and does nothing. It becomes active through a key in `rules.json`, with a height in the
future. All operators install the same file before that height.

While the heights are ahead of the tip, a node with the new file and one with the old file stay connected, and both show the
difference in the log and in `/status` `peerWarnings`. This holds only for a key that carries its own height. A key without one counts as in force
at once, and the peers are dropped.

**A node that does not upgrade before height H:**

- *New program, old rules file:* it warns until H. From H on it drops, and is dropped by, the peers with the new rules. It follows the old rules
  alone or with others like it: a chain of its own. It does not stop by itself. Payments seen there mean nothing on the other chain.
- *Old program, new rules file:* do not do this. An old program ignores rules keys it does not know, shows the right `rulesHash`, and
  still breaks the rule. **The hash proves the file, not the program.** That is why the version is checked first.
- *Old program, old rules file:* as the first case.

To come back after H: stop the node, install the program and the rules file, and start it with `--rules-hash` and a peer. Blocks above H that break
the new rules are refused when the file is read again, and the right ones come from the peers. If the node stays below H, move `zincir.jsonl` away
(keep it, and keep the vote log in place) and let it download the chain.

### Rollback

- **Before H**: stop, put the old program and, if it was changed, the old rules file back, start. The data files are the same. If a release
  changes a file format, its notes say so; then restore the backup, with the caution about votes above.
- **From H on there is no rollback for one node.** The old rules are another chain. A fault found after H needs a new release that all operators install.
- A height can be moved or taken back only while it is ahead of the tip, with a new rules file and hash, installed by everyone.

## Activating finality v2

The order matters. Do not start a step before the one above it is confirmed.

1. **The release everywhere.** Publish the release that supports the pinned start block (`finalityV2Start`).
   Every operator installs it with the **old** rules file. An older program drops peers that announce the pin, and would not apply it.
2. **Check the version, node by node.** Every known node must show the release's number in `/status` `version`, and its operator
   confirms the commit from `jjnet --version` or the start log; the commit is not public. `peerVersionClaims` on your own node shows peers you may have forgotten. An unknown node is a reason to wait, not to assume.
3. **Enough members.** At least 5 scored finality members, run by at least 3 operators.
4. **The rules file with the pinned start block.** Choose S: an existing, recent block, final under the old rule, whose state has those members.
   `finalityV2Start` holds its height and hash. The node warns when the set at S has fewer members than `finalityMinMembers`.
5. **The height in the future.** The same file sets `finalityV2Height` H, with time for every operator to install it, and `strictBlockHeight`
   at or below H (if the network does not have it yet, the same future height: a past one would make old blocks invalid). The program refuses a pin
   without the height, so steps 4 and 5 are one file. Rehearse it on a copy of the chain with `verify-chain`. Publish the file and its rules
   hash in two places. Operators install it as in "Every upgrade", with `--rules-hash`.
6. **Check again before H:** every known node reports the new `rulesHash` *and* the version of step 2. If one is missing, move H while it is
   still ahead.
7. **After H:** `/status` `finalityV2`: `active`, then the first final voted by the members, then finals at a normal pace, `halted` stays null.
8. Only then consider `bondHeight`.

## Recovery drill

Run it before you need it. `scripts/recovery-drill.mjs` (Node.js 21.7 or newer) has two commands:

- `check <data directory> [--rules-hash <hash>]` reads a stopped node's directory or a backup and reports damage. It writes nothing.
- `run --program <jjnet>` plays the three cases below on two throwaway nodes of its own.

What the node does in this version (recorded by `tests/recovery.rs`):

| Case | What the node does | What you do |
|---|---|---|
| Chain file, last line cut off (power loss) | Starts one block lower. **Gap:** the next block is written onto the cut-off line. At the start after that, all blocks since the crash are missing and must come from peers; a node without peers has lost them | Before starting, remove the part after the last line break |
| Chain file, a damaged line in the middle | Skips the line without a word and cannot use any block after it. Downloads them again and appends them; heals with a peer. **Gap:** nothing in the log | `check` names the line. Let it heal with a peer, or restore the file |
| Chain file, a byte that is not UTF-8 | **Gap:** ignores the whole file without a word, at every start, and appends to it again | Move the file away or restore it |
| `rules.json` missing | With `--network`, or if a peer answers with the rules of a named network: refuses to start. **Gap:** without `--network`, and with no peer answering, it starts with no rules at height 0, and if it mines, it writes another chain's blocks into the same file | Always start with `--network` on a named network. Put the file back, or `--rules-hash` and a peer |
| `rules.json` broken | Refuses to start | The same |
| Vote log, a broken line (also a cut-off last one) | Does not vote; `/status` `finalityV2.voteLog` says so | Remove only a cut-off **last** line: the vote is sent after the line is on disk, so that vote was never sent. This holds for the node's own directory only; in a copy made while the node ran, and for any other damage, treat it as a lost log |
| Vote log not readable, or a byte that is not UTF-8 | **Gap:** taken as no log at all, so the node votes (the prepared change fixes this) | Do not start a member on it |
| `kimlik.json` missing | Starts with a new identity, as somebody else | Compare `adres`; restore the file |
| Restored backup | Starts where the backup ends and catches up from peers. Votes: see "Restoring a member node" | |

After moving the chain file away, keep `oy-kaydi.jsonl`: the node reads back its own votes only from blocks it already has when it
starts. A node without its chain has also forgotten which blocks were final, and follows what its peers show it. Start it with peers you
trust, and with finality v2 compare a recent final block with another operator, or pass it as `--finality-checkpoint`.

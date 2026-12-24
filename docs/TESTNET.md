# The public test network: runbook

For the maintainer and the people who run its machines. **It does not run yet.** This file and [`ops/testnet`](../ops/testnet) are the
preparation. For people who only want to take part: [`TESTNET-JOIN.md`](TESTNET-JOIN.md).

- Its coins have no value, now or later. The network can be reset at any time; then everything on it is gone.
- It is a network of its own, with its own name. Nothing of it can be used on another network, and nothing is carried over.
- Every rule is active from block 1, except finality v2 and bonds. Finality v2 comes when at least 5 members are scored, bonds after that.
- **Known limit until then:** finality before v2 does not hold against members that contradict themselves. A second final block at the same height is
  taken, and a final block on another branch can replace an earlier one, also if every member followed its own node. So do not treat a block as
  irrevocable. `jj-fable-test-1` has no finality v2 (`finalityV2Height` is not in its rules).
- Each node and each prober gets a machine that does nothing else. `setup.sh` refuses a machine on which something else listens.

**At first the project runs everything: all nodes, all finality members, all three probers. So the first test shows no independence.** It
shows that the program, the rules and this runbook work. It does not show that finality, scores or the order of blocks hold against anybody, because one person
could change all of them. The announcement says this in the same words. "When outside operators join" says what changes, and when.

| File in `ops/testnet` | For |
|---|---|
| `rules.mjs` | makes the rules file, checks it with the real program, later adds finality v2 and bonds. The reason for every value is in it |
| `server/node.conf.example` | the settings of one machine |
| `server/setup.sh` | user, directories, services, firewall |
| `server/update.sh`, `restore.sh`, `drill.sh` | update with a way back, restore a backup, cut a node off for a drill |
| `server/backup.sh`, `server/units/` | the daily backup and the systemd units |
| `docker/` | a node and a prober in containers, for a machine that also does other work |
| `watch.py` | table and alarms from `/status`; also the health check on the server |

The scripts that change a machine print every command, can be run again, and have `--dry-run`, which needs no root. The node, the prober, the
backup and the health check run as the user `jj-testnet`, without a shell or any privilege.

## What one server can show, and what it cannot

| Machines | Shows | Does not show |
|---|---|---|
| 1 node | the rules load, blocks are mined, others can join and sync, the public port holds, restart, backup, update | any finality: the program needs 3 scored members. No partition, no loss of a machine. If it is off, the network is off |
| 1 node + 2 or 3 probers | scores, the middle of three columns | the same. **With only one prober running, nobody gets a score:** the two silent ones count as 0.5, below the threshold |
| 3 nodes + probers | finality before v2 | finality with one machine down: all 3 must sign |
| 5 nodes, all run by the project, + probers | that finality v2 and bonds work as programmed; one lost member, partitions | any independence. One person holds every vote and every score |
| 5 nodes of 3 operators + probers of several operators | the same, and that no single operator decides alone | that strangers behave like this when the coins are worth something |

Several nodes on one machine count as several members for the program, but they fail together. Do not count them here. Seeds and probers belong
on separate machines, better with separate operators and providers. A prober opens no port, so it can run behind a home connection.

Machines at different providers protect against a failed provider. They do not make one operator into several.

### A rented server does not mine

Many providers forbid mining in their terms, and some switch a machine off when they suspect it. So read the terms first, and set `MINING_THREADS=0` in `node.conf` on every rented machine unless the provider allows it. The node still checks every block, which takes one
RandomX computation each (about 20 ms, once a minute). That is the same library that miners use, so ask the provider if its terms are not clear.

What such a node does:

| It does | It does not |
|---|---|
| has a fixed address, so others find the network through it (a seed) | make blocks |
| checks, keeps and passes on blocks, transactions, sites, mail and messages | keep the network going alone |
| gets scores from the probers, and so a share of the rewards | need a faster processor |
| signs finality votes as a member once it is scored | |

**Blocks then have to come from elsewhere:** from computers at home, at least two of two people, one thread each. If none of them runs, no block comes, nothing is confirmed and nothing becomes final until one is back. A miner needs no open port.

A prober needs no open port either, and `node.conf` has one role for each machine. So it runs on another computer, also at home. A prober on the same machine as the node would not notice when that machine cannot be reached from outside.

**Free servers:** some providers take back machines that look idle. A node without mining uses a few percent of a processor and 0.3 to 0.6 GB of memory, so it looks idle. Read the conditions, and do not let the only seed depend on such a machine.

### When outside operators join

Count operators, not machines. Two people who share an employer, a household or an administrator count as one. With n members, finality v2 needs more than two thirds of the votes.

| Who runs what | What can be said then | What still cannot |
|---|---|---|
| The project runs everything | the software works | anything about trust. The project alone can finalize, stop finality, and choose who is scored |
| Outside people run nodes that are not scored | others can join, sync and check every rule themselves; the project cannot spend their coins or make an invalid block valid | finality and scores are still the project's |
| Outside members are more than one third (2 of 5, 3 of 7) | the project cannot finalize alone any more: without them nothing becomes final, except as RECOVERY after their members were silent for a day or more | it can still stop finality, and its probers still decide who is a member |
| Outside members are more than two thirds (4 of 5, 5 of 7) | finality goes on without the project | as above, the probers |
| One of three probers is outside | if the two others disagree, it decides; wrong results have a witness | the project's two still decide every score when they agree ([`PROBERS.md`](PROBERS.md)) |
| Two of three probers are outside, with different operators | no single operator decides who is a member | two operators together still can |

For results that count, the network needs at least 5 members of at least 3 operators, none of whom can finalize alone, and at least two probers outside the project.
With 5 members an operator with two of them can still stop finality; 7 members of 4 operators, at most two each, remove that too.
Finality v2 may be switched on earlier, with 5 scored members that the project runs, as a technical rehearsal. Every result then carries the remark "run by the project
alone" and does not count for "When it is a success". Bonds wait for 3 operators in any case.

Keep a public list: operator, node, prober, since when. It shows at any time which row applies. If an outside operator leaves, the row can change back; say that too.

## Who does what

| Who | Does |
|---|---|
| Maintainer | program and hashes, rules file, announcement, steps of finality v2 and bonds, decision to reset |
| Node operator | one machine: setup, updates within the announced time, backups, answers when called |
| Prober operator | one machine with one prober key; adds new nodes to its list |

Every operator gives the others a way to be reached that does not depend on the network.

## Phase 1: start

1. **Maintainer: program.** Use a signed release if there is one. There is none yet, so build one commit twice on Ubuntu 24.04 with
   `scripts/repro-build.sh --commit <hash> --out out` and pass the file and its SHA-256 to the operators by different ways. All machines get
   the same file. (It needs glibc 2.39: Ubuntu 24.04, Debian 13 or newer.)
2. **Each machine: prepare.** A new machine with SSH by key only, and nothing else on it. Switch password logins off, install the system's
   security updates and turn on automatic ones, check that the clock is synchronized. `git clone` the repository there (not a copy from a
   Windows checkout: its line endings break the scripts). Copy `ops/testnet/server/node.conf.example` to `node.conf` and fill it in.
   `bash ops/testnet/server/setup.sh check node.conf` says whether the machine fits.
3. **Prober operators: keys.** With `ROLE=prober`, `sudo bash ops/testnet/server/setup.sh install node.conf --program <jjnet> --sha256 <hash>` makes
   the key on that machine and shows its address. Write the key file (`/var/lib/jj-testnet/deneyici.json`) down offline. Only the address leaves the machine.
4. **Maintainer: rules.**
   ```
   node ops/testnet/rules.mjs make --network <name> --probers <address>,<address>,<address> --out rules.json
   node ops/testnet/rules.mjs check rules.json --program <jjnet>
   ```
   The second command starts the real program with the file and shows the rules hash that it reports. Publish file and hash in two places that do
   not depend on each other. From here on the file is not edited: any change of a key without a height splits the network. Addresses of
   seeds are therefore not in it but in `node.conf`.
5. **First node.** `NETWORK` and `RULES_HASH` in `node.conf`, `PEERS` empty, `MINING_THREADS=1` (0 on a rented server, see "A rented server does not mine"; then start a miner at home right after it). Then, on that machine:
   ```
   sudo bash ops/testnet/server/setup.sh --dry-run install node.conf --program <jjnet> --sha256 <hash> --rules rules.json
   sudo bash ops/testnet/server/setup.sh install node.conf --program <jjnet> --sha256 <hash> --rules rules.json
   sudo bash ops/testnet/server/setup.sh firewall          # then log in a second time
   sudo bash ops/testnet/server/setup.sh firewall-keep
   sudo bash ops/testnet/server/setup.sh start
   ```
   The firewall removes itself after 5 minutes if `firewall-keep` does not follow, so a mistake does not lock you out. If the provider has a
   firewall of its own, open the same two ports there.
6. **From another machine:** `curl http://<host>:7821/tip` answers; ports 7801 and 7811 do not. `POST /pay` on 7821 answers 403.
7. **The other nodes,** one after the other. `PEERS` holds the line that `start` printed on the nodes before (`<identity>@http://<host>:<port>`):
   the identity in front protects the first contact. Then add the new nodes to `PEERS` of the first one. At least two machines of two operators mine; they need not be servers.
8. **Probers.** `PROBE_NODES` lists every node with an open port, the same list on all three. Then `setup.sh firewall`, `firewall-keep`, `start`.
   The interval is 300 s in this phase: a new node reaches the threshold with its third good round, after about 10 minutes, and a dead one falls
   below it after about 25.
9. **Watch** from a machine outside (see "Monitoring") for two days before the announcement.
10. **Announce:** name, rules hash, addresses with identities, the hash of the program, the link to `TESTNET-JOIN.md`, the sentences in bold
    at the top about who runs everything, that coins are worthless and the network may be reset. In the same change correct the places that say there is no public network: `README.md`,
    `THREAT_MODEL.md`, `PROTOCOL.md`.

**New nodes of other people:** they can sync and mine without asking. To be scored, and so to become a finality member, a node needs an open port
and must be in the list of at least two probers. Its operator sends the address; the prober operators change `PROBE_NODES` and restart the
prober. A node that its probers no longer test loses its scores after a week ([`PROBERS.md`](PROBERS.md)). One record of a prober has room for 5000 nodes; with more than about 125 new ones at once its first round takes several blocks.

## Phase 2: finality v2

Follow [`UPGRADING.md`](UPGRADING.md), "Activating finality v2"; the order matters. When phase 1 has met its criteria and at least 5 members are scored, run by at
least 3 operators (or by the project alone, as a rehearsal that does not count):

1. Every known node runs the same release. Compare versions in the table of `watch.py`, and ask each operator for the commit.
2. `node ops/testnet/rules.mjs pin rules.json --node http://127.0.0.1:7801 --out rules-v2.json` (on a node, or through an SSH tunnel). It takes the newest
   final block as S and sets H four days ahead. It refuses with fewer than 5 scored members. It lists them: ask who runs each one.
3. `rules.mjs check`, then publish file and hash as before.
4. Every operator: `sudo bash ops/testnet/server/update.sh to --rules rules-v2.json --rules-hash <hash>`, one node at a time, all of them more
   than 1440 blocks (a day) before H. Joining people need the new file too; without it they are on a chain of their own from H on.
5. A day before H, `watch.py` with all nodes: one rules hash, no node that withholds its votes. If one is missing, publish a file with a later H.
6. After H: the first voted final, then new finals all the time. Then the prober operators set `PROBE_INTERVAL=900` in `node.conf` and run `setup.sh install`
   again (the same command as the first time), then `sudo systemctl restart jj-testnet-prober.service`: member sets change only every 12 hours now, and the chain grows more slowly.

## Phase 3: bonds

After the criteria of phase 2. `node ops/testnet/rules.mjs bonds rules-v2.json --node http://127.0.0.1:7801 --out rules-bonds.json` sets `bondHeight` two days
ahead and refuses while finality does not work normally. Install as in phase 2. The bond is 10 JJ. Scored nodes receive half of every block
reward, so a member earns that soon if its rewards go to its own identity (`setup.sh` leaves it so). Each operator, on the server:

```
sudo -u jj-testnet /opt/jj-testnet/current/jjnet bond --identity /var/lib/jj-testnet/node/kimlik.json --expect-network <the name in rules.json>
```

Scores alone still decide for two epochs (a day) after `bondHeight`. After that the bond is needed as soon as three candidates have one, and after 8 epochs
in any case. Have all members bonded within the first day.

## When it is a success

Proposed values; the maintainer confirms them before the start. Each phase begins with a clean count. Anything that needs a change of the code
is fixed first, and the count of that phase starts again.

| Phase | Criteria | What it lets the main network do |
|---|---|---|
| 1 | 14 days in a row with blocks, no reset. At least 5 nodes of 3 operators, 3 probers. The newest final block never more than 30 blocks back, planned drills aside. One chain. Three people outside the project joined with `TESTNET-JOIN.md` alone. Drills 1 to 4 and 8 passed | shows that a stranger can join, and that updates and restores work |
| 2 | 30 days with finality v2, each epoch with a normal final (not RECOVERY), planned drills aside; no halt that nobody can explain. Drills 2 to 7 passed. The activation was done by this runbook, without help from its author | the steps for activating finality v2 have been done once on a real network |
| 3 | 30 days with bonds. At least 5 members of 3 operators bonded. One member left with `unbond` and got its bond back; one new identity bonded and became a member. No honest member was slashed | bonds work in practice. It does **not** show that they are safe on the main network, where coins have to be spread first |
| All | every fault found is closed or written down with a decision; no open report of a serious weakness; memory and disk grew as calculated below | |

What it can never show: how the network behaves when its coins are worth attacking, an outside audit, a second implementation, probers that are independent.

## Monitoring

```
python3 ops/testnet/watch.py http://<host>:7821 http://<host>:7821 ...
```

from any machine with Python 3: a table of all nodes, then the alarms. Exit code 1 means an alarm, 2 that no node answered. On a node the same program
runs every 5 minutes (`journalctl --namespace=jj-testnet -u jj-testnet-health`) and also looks at disk and memory. If the node does not answer three times
it is restarted; a node that is still reading its chain is left alone.

**Nobody is told.** There is no outside service here, and a server that is down cannot report itself. Someone has to run the command, or a machine
outside runs it on a schedule and reacts to the exit code. Decide who looks, and how often, before the start.

| What | Warning | Alarm | First thing to look at |
|---|---|---|---|
| No answer | | at once | the machine, then the log |
| Newest block | 15 min | 30 min | do the miners run? `clockWarning`? |
| Behind the highest node | 3 blocks | 10 blocks | peers, log |
| Blocks without a new final | 30 | 360 (half an epoch) | which members are down, do the probers run? |
| Peers | fewer than 3 | none | firewall, `PEERS` |
| Clock correction | 5 s | 60 s, or `clockWarning` | `timedatectl` |
| Free disk | 25 % | 10 % | see "What a server needs" |
| Memory of the limit | 70 % | 85 % | the same |
| Message score | below 0.70 | | the prober's log |
| Versions | more than one | | who has not updated; a peer's version is only its claim |
| Rules hashes of your nodes | | more than one | wrong only if it was not announced |
| Same block 6 below the tip | | two chains | partition; compare with other operators |
| `halted`, RECOVERY, `voteQuarantine`, `ignoredBranches`, `unverifiedFinals`, `diskWarnings` | | any | README.md, UPGRADING.md |

Logs: `journalctl --namespace=jj-testnet -u jj-testnet`. They are kept for at most 30 days or 300 MB and contain addresses of peers.

## Backup, update, restore

- **Backup:** daily, 7 days, in `/var/backups/jj-testnet`, on the same disk. Once a week, and before each phase, copy the newest one away:
  `ssh <server> 'sudo tar -C /var/backups/jj-testnet -cz <date>' > <date>.tgz`. It holds the node's identity and transport key: store it encrypted. Check it
  with `scripts/recovery-drill.mjs check <directory>`.
- **Update:** `update.sh to --program <jjnet> --sha256 <hash>`. It compares the checksum (and the signature, if given), makes a backup, changes, starts,
  and goes back by itself if the node does not come back right. One node at a time. The system's own updates are separate: after a restart of the machine the node starts by itself.
- **Back:** `update.sh rollback`. Refused when a rule of the new file is already in force, because the old rules are another chain from there.
- **Restore:** `restore.sh <backup directory>`. Read UPGRADING.md, "Restoring a member node", first. With a bond, use a new identity instead.

## A miner goes on alone

**What it looks like.** The seed and everybody behind it stand at one height, and a miner that cannot be reached from outside (at home, behind a router) goes on. The seed missed one of its blocks, so it takes none of the later ones, and it cannot fetch the missing one. From 0.2.0 on the miner's `peerWarnings` say
`NO PEER TAKES MY BLOCKS ...`, and those of the seed `blocks arrive that follow on none here ...`; before, the seed only says `no new block`. Restarting the miner, the seed or a follower does not help, because all of them only fetch.

From 0.2.0 on the miner hands the missing blocks over itself (PROTOCOL.md, "Handing over missing blocks"), 300 a minute and as many as it takes. It has to run the newer program; the seed need not. An older miner needs the repair by hand. It was done twice: on 2026-12-18 with a gap of 32 blocks, and on 2026-12-21, after two days in which nobody looked,
with a gap of 472 (seed at 1639, miner at 2111). The seed checked 512 blocks in 43 seconds.

**First stop the miner.** Then the gap does not grow. Nothing is lost.

1. Copy the miner's `zincir.jsonl`. Note its SHA-256 and the number of lines: one for each block.
2. Stop the seed. Keep its own `zincir.jsonl` under another name. Put the miner's file in its place, for the same user and readable only by that user. Compare the SHA-256 there. In a container:

   ```
   docker stop -t 30 jj-seed
   docker run --rm -v jj-seed:/data --entrypoint sh jj-testnet -c 'cp -p /data/node/zincir.jsonl /data/node/zincir-old.jsonl'
   docker run --rm -i -v jj-seed:/data --entrypoint sh jj-testnet -c 'umask 077; cat > /data/node/zincir.jsonl' < zincir.jsonl
   docker run --rm -v jj-seed:/data --entrypoint sha256sum jj-testnet /data/node/zincir.jsonl
   ```
3. Start the seed. Its log says how many lines it read; that must be all of them, and `/tip` must show the miner's last height. The node checks every block itself, also in a file from somebody else.
4. Start the miner. Within a few minutes all nodes have one tip, and it grows. If the seed stands still again, stop the miner and begin again.

If step 3 fails, stop the seed, put the old file back and start it.

**Only if nothing but the missing blocks is different.** If the seed went on with blocks of other miners, there are two chains, and this would throw one away. Compare first: the block at the seed's height must be the same one in the miner's file. With finality, read "Restoring a member node" in [`UPGRADING.md`](UPGRADING.md) before
files of a member are touched.

## Faucet

The node has a test faucet, `POST /pay` with `--faucet 1`. **It is not fit for the public, and it stays off.** The services here do not turn it on, and the
public port refuses `/pay` in any case. What is missing:

- The caller chooses the amount. One request can take everything the node has.
- No limit per address, per person or per day, and no list of who got what.
- It pays from the node's identity. That key signs the finality votes and holds the bond.
- It puts its payments into the queue without the limits that other transactions meet there.
- Pages cannot use it: it refuses requests from browsers, rightly.

A public faucet would be a separate small program with its own wallet, which it refills by hand: a fixed amount, one payment per address and per
network range and day, a daily total, a work stamp or another brake, a log, an off switch. Until somebody writes one, people mine (one thread is
enough) or ask, and the maintainer sends a few JJ with `jjnet send`.

## Reset

**Reasons:** a fault in the consensus rules that needs other rules from block 1; a split nobody can repair; someone with far more hash power
makes it useless. A full disk or one bad node is no reason.

1. Announce it with date and reason, 7 days ahead if the network still works.
2. Keep the last state for the record: the rules file and one copy of `zincir.jsonl`.
3. **New name,** for example the next number. The root of a chain depends only on the name: with the old name, old blocks would fit on the new chain.
4. `rules.mjs make` and `check` with the new name. Prober keys can stay.
5. On each node: `sudo systemctl disable --now jj-testnet.service jj-testnet-health.timer jj-testnet-backup.timer`, then
   `sudo mv /var/lib/jj-testnet/node /var/lib/jj-testnet/node.<old name>` and `sudo mv /etc/jj-testnet/previous /etc/jj-testnet/previous.<old name>` (if it is there).
   Change `NETWORK`, `RULES_HASH` and `PEERS` in `node.conf`, and continue with phase 1, step 5. Identities are new as well. If the program changes too, remove the link `/opt/jj-testnet/current` first.
6. Change the list of the probers and restart them. Delete the old directories once nobody needs them.

## Drills

Announce each one, except the first. Write down: start and end (time and height), what the table showed, what was not as described here. One drill at a time,
and the next only when finals come normally again. Drills 3 to 5 need at least 5 members.

| # | Drill | How | Passed when |
|---|---|---|---|
| 1 | Crash | `sudo systemctl kill -s KILL jj-testnet`; then a hard restart of the machine | the node is back by itself with the same identity and catches up |
| 2 | Restore | `restore.sh` with yesterday's backup on one member | it catches up. With finality v2: the others go on finalizing, `voteQuarantine` ends after about a day, it votes again |
| 3 | One member lost | stop one node for more than 1440 blocks (a day) | finals go on; with finality v2 it leaves the set and returns by voting after the start. The first server must have its turn |
| 4 | Partition, short | `drill.sh cut 120` on one node | the others go on. The cut node mines alone or stands still, follows the others within minutes after the end; one chain |
| 5 | Partition, long (finality v2) | `drill.sh cut 480` on one node: longer than the 300 blocks a node can go back step by step, shorter than a day | it loads the other chain as a whole (`DEEP RESYNC` in its log), no halt |
| 6 | Upgrade | all nodes to another program, one after the other; `rollback` on one; `update.sh` with a wrong checksum on another | finals go on, the rollback works, the wrong file is refused |
| 7 | Halt and checkpoint | **not on this network:** it needs members that break the rules, or two long partitions at once. Run `node tests/e2e/finality-v2-resync-test.mjs` on a computer. Then play it with the operators: "your node says HALTED": who compares which block hash, over which channel, who decides, what exactly is typed | each operator finds the steps in THREAT_MODEL.md, "When a node halts", without help, and nobody just restarts |
| 8 | Probers | stop one prober for a day; then replace one key with `proberSchedule` and a height some days ahead (PROBERS.md) | no score jumps, no member lost |

Two of five members down, or a cut between two and three, stops finality v2: 4 of 5 must vote. It returns after several epochs, marked RECOVERY. Do that at
most once, as the last drill of phase 2, and never longer than 20 hours: sides that both finalize and meet after about a day stay split.
For a cut between groups, run `drill.sh cut <minutes> <addresses of the own side>` on every node of the smaller group at the same time. Nodes of other people are not in those lists and are cut off too.

## What a server needs

Measured on 2026-12-15 on a laptop (Core i7-11800H, 8 cores, Ubuntu 26.04 in WSL, low priority): 5 nodes and 3 probers with these rules, but blocks every 3 seconds and
a new RandomX key every 40 blocks; about 105 blocks and 1,680 transactions. Memory of the chain measured separately on Windows, without RandomX. The rest is calculated, marked "estimate".

| | Measured | For a server |
|---|---|---|
| Memory, RandomX | 271 MB with one key, 540 MB from the second key on (block 2,113), 815 MB for a moment at each key change on a node that mines | always |
| Memory, chain | a whole node on Linux with one RandomX key: 271 MB at 2,000 blocks, 288 MB at 100,000 (5 nodes), 307 MB at 20,000 with finality v2 (`tests/node_memory.rs`). Block contents stay on disk | about 20 MB for each 100,000 blocks, plus the newest blocks, at most 64 MB |
| Record of a prober | 349 bytes and 2 per node, one for each prober and round (`proberRecordHeight`, which `rules.mjs` sets) | about 0.1 MB a day at 900 s, 0.3 MB at 300 s |
| Empty block | about 450 bytes | 0.6 MB a day |
| Mining | 30 hashes per second and thread | one thread keeps one processor fully busy. Nothing in the node lowers its priority on Linux |
| Processor without mining | about 5 % of one core at 20 times the block rate | small (estimate: 1 to 2 %) |
| Ordinary start | 0.3 ms per block at 5 nodes, 0.9 ms with the votes of finality v2. The proof of work of blocks this node verified before is not computed again (`verified-chain.json`) | after 90 days under 1 minute, with votes 2 minutes, on a small server more (estimate) |
| Start with a full check: the first one after a restore, after the chain file was changed by anything but the node, or with `--recheck` | 17 to 33 ms per block more | 25 to 50 s per day of chain; after 90 days 40 to 70 minutes on this laptop, on a small server more (estimate). Plan for it in the restore drill |
| Sent | 1.8 kB/s with 4 peers without transactions, plus about 14 times the new bytes of the chain | about 0.2 GB a day with 4 peers; 10 to 50 GB a month with more peers and people who join (estimate) |

Growth of the chain file with three probers (estimate from the sizes of the single parts, without other transactions). The interval of the probers hardly matters any more:
at 300 s instead of 900 s about 0.2 MB a day more.

| Nodes | Before finality v2, per day | With finality v2 (469 bytes per member and block), per day | A year with finality v2 |
|---|---|---|---|
| 5 | 1.4 MB | 4.8 MB | 1.8 GB |
| 10 | 2.2 MB | 9 MB | 3.3 GB |
| 50 | 8 MB | 42 MB | 15 GB |

Mail and messages are kept outside the chain file. The probers send some too: after a year about 20 MB. The file is cleaned when the node starts.

So for one node:

| | Least | Recommended |
|---|---|---|
| Processor | 1 core with AES, x86_64 or 64-bit ARM, no mining | 2, one of them for mining where that is allowed |
| Memory | 2 GB, with a lower `MemoryMax` | 4 GB, with the limit of 3 GB in the unit |
| Disk | 15 GB | 40 GB (sites and mail of users also land here: up to 1 GB of mail, sites as many as people pay the stake for) |
| Traffic | 50 GB a month (estimate) | 200 GB a month, for floods and many new nodes |
| Network | one public IPv4 address, one open port | the same |

A prober needs far less: its service may use 512 MB (estimate, not measured), no open port.

Memory should stay nearly the same from week to week. If `watch.py` shows the memory alarm, that is a fault to look into, not normal growth: write down height, number of addresses and the
time since the start, then restart the node. The main network has the same limits.

## Not tried yet

No script has run as root on a real server. `setup.sh`, `update.sh` (with an undone update and a rollback) and `restore.sh` ran with the real program on a
pretend system: other paths, and stand-ins for systemd and for changing owners. The firewall rules were loaded in an isolated network namespace, and the node and
RandomX ran under most of the unit's restrictions. Not tried at all: the complete units, their timers, the separate journal, the firewall's 5-minute undo, the prober
service, `drill.sh` on a running node, and phases 2 and 3 to their end. Try all of it on the first machine before others use it.

`jjnet setup` and the list of known networks exist ([`JOINING.md`](JOINING.md)), but this network is not in the list and there is no checkpoint key yet. Until a release has both, people
join with the rules hash and an address, as in `TESTNET-JOIN.md`.

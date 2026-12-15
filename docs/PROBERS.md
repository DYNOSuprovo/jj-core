# Probers: who runs them and how they are changed

Probers are the keys that write probe records (`deneme`, or `denemeler` from `proberRecordHeight` on). Their results set the work scores, and those scores decide who receives a reward share and which nodes are finality candidates. This document is the operating procedure for probers. The consensus rules themselves are in `src/chain.rs` and PROTOCOL.md (`probers`, `proberSchedule`, `proberSetHeight`, `proberRecordHeight`, `scoreHeight`; "Prober records").

## What the rules guarantee, and what they do not
- From `proberSetHeight` on, every authorised prober has its own score column, and the effective score is the lower median of the authorised probers' columns. A single dishonest prober out of three cannot make a node a member, nor drop an honest one. Two out of three can.
- The rules cannot tell who runs a key. Three keys held by one person give no protection at all. **Independence comes only from this procedure, not from the code.**
- The rules require `proberSetHeight` ≥ `scoreHeight`. Below `scoreHeight` the start score is 0.7, which is above the threshold, so silent probers would count every node as a member.

## The set
- **Size:** three probers. That is the smallest set in which one fault is tolerated. A larger set is better once more independent operators exist; keep the count odd.
- **Operators:** each prober is run by a different person, on a different machine and network (a different provider or home connection). No operator holds another prober's key.
- **Public list:** the operators and their addresses are listed in the rules file history and in the release notes.

### Public test network
On the public test network all three probers are run by the project. **That gives no independence.** It only exercises the mechanics: three columns, the median, and schedule changes. It must be stated as such in the test-network announcement.

## Keys
- **Generation and storage:** each operator creates the prober key on the machine that runs it, from a fresh seed. The seed is written down offline and never stored in chat, mail, cloud notes or the repository.
- **Separation:** the prober key is used for nothing else: no wallet funds, no node identity, no mailbox.
- **On disk:** the key file lives in the prober's data directory with owner-only permissions, and the machine runs nothing else that is reachable from the internet.
- **Rotation:** at least once a year, and immediately after any doubt.

## Interval

`jjnet prober --interval <seconds>` is the time between two rounds; all probers of a network use the same. The default is 900. **A network without finality v2
sets 300 explicitly.** No consensus rule knows the interval: a score moves with each record, so the pace of the records is the pace of the scores.

| | Good or failed rounds | 300 s | 900 s |
|---|---|---|---|
| A new node reaches 0.6 and counts as a member | 3 good | 10 minutes | 30 minutes |
| A node with a full score stops and falls below 0.6 | 5 failed | 25 minutes | 75 minutes |
| A node that was away for a day or more is back at 0.6 | 9 good | 45 minutes | 2 hours 15 minutes |
| Single results in the chain, per day, 5 nodes and 3 probers | | 7 MB | 2.4 MB |
| Compact records (`proberRecordHeight`), the same network | | 0.3 MB | 0.1 MB |

- **Finality v2:** the member set changes once per epoch (about 12 hours) and drops members that do not vote, so the slower pace changes almost nothing.
- **Before finality v2** the members of each block are the nodes that are scored at that moment. A dead member counts until its score has fallen, and more than two thirds of the members must sign. In a small
  set, for example one of three, no block becomes final in that time. Hence 300 s.
- **Rewards:** a dead node keeps its part of the service share for the same time. On the other hand a restart of some minutes costs a node nothing.
- A shorter interval is for tests. At 20 s, the earlier default, three probers write 105 MB of single results a day for 5 nodes, and more than 5 nodes no longer fit in the blocks of the built-in miner.
  With compact records it is 4.7 MB, but a prober can write one record per block: an interval below the block time piles up rounds.

## Compact records (`proberRecordHeight`)

From that height on a prober writes one record per round with the results for all its nodes, instead of one transaction per node and kind. The same results give the same
scores, to the last bit. Three probers at 900 s, measured (`tests/prober_records.rs`, `what_a_record_costs`):

| Nodes | Single results, per day | Compact records, per day | One record |
|---|---|---|---|
| 5 | 2.4 MB | 104 KB | 359 bytes |
| 50 | 23.6 MB | 130 KB | 449 bytes |
| 500 | 236 MB, more than the built-in miner's blocks take | 389 KB | 1,349 bytes |

A node costs 90 bytes more in the first record that names it. What an operator notices:

- **The program follows the rules by itself.** It asks its node which form the next block takes. It can run through the height without a restart: results that were not mined in time go
  out in a record. A program from before this rule writes nothing that counts after the height; update it before.
- **Rounds wait for the chain.** A record waits until the one before it is in a block. The program keeps up to 100 rounds in memory, in order, and warns when it gives up the oldest. A stop of
  the program loses those that wait.
- **A round counts as a whole.** A miner that leaves the record out delays all its results. The single results no longer have signatures of their own; the record has.
- **A prober numbers its own nodes,** up to 5000 (`proberNodesMax`). With more than about 125 new nodes at once the first round takes several blocks.
- **A node that a prober no longer tests** gives its number back after one to two weeks (`proberNodeIdle`). Its scores stay as they are, as before: a node that every prober stops testing keeps
  its last score, and its share of the rewards. Before you take a dead node off the list, let its score fall.
- One key, one running program. Two with the same key always disturbed each other; now they also lose rounds.

## Changing the set: `proberSchedule`
Changes take effect from a height through the rules key `proberSchedule: [{ "height": H, "probers": [...] }]`. Choose H far enough ahead that all node operators can update their rules file before it: at least two days of blocks, and more for a planned change.

When the set changes at height H:
- a prober that leaves stops counting from H, and its columns are pruned;
- a prober that joins starts from the current effective score, so no score jumps at H.

### A prober goes offline
- Its last results keep counting. For a node it never tested it counts at the start value (0.5, below the threshold). With the lower median, the remaining two still decide, as long as they agree.
- If it stays offline for more than a day, replace it by a schedule change. With two silent probers the scores are frozen: a node that stops working keeps its membership, and a new node cannot get in. Act before that.

### A prober key is compromised (or its operator acts against the network)
1. Announce it.
2. Publish a schedule change that removes the key at the nearest safe height. Use a replacement key from another operator, or the two remaining probers until a third is found.
3. Until H, the compromised key is one of three columns. With the lower median it cannot change membership on its own.
4. Review its recent probe records, and record any wrong results in the incident note.

### An operator wants to stop
Use the same schedule change, with notice. Ideally the replacement operator is ready at the same H.

## Checks before a schedule change
- Every key in the new list has signed a test probe record on the test network.
- `proberSetHeight` ≥ `scoreHeight` still holds (and `proberRecordHeight` ≥ `proberSetHeight`), and the rules file passes the node's load checks (`rules invalid` otherwise).
- The change is announced together with H, the old list and the new list.

## Later
Bonded membership (rules key `bondHeight`, PROTOCOL.md "Bonded membership") makes finality membership depend on a locked bond as well as the score. Probers can then no longer bring in an identity without a bond. A dishonest majority of them can still keep everyone else out until only its own bonded identities remain; see [`THREAT_MODEL.md`](../THREAT_MODEL.md). It is meant for test networks first; a chain without `bondHeight` relies on the prober rules above.

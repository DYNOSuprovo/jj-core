# JJ protocol names

JJ started as a Turkish project. Some names are part of data that is already signed, hashed or stored on the running
chain, so they cannot change: if they did, existing signatures, addresses and proofs of work would no longer verify.
These names are listed below with their English meaning. The same tables are in [`src/wire.rs`](src/wire.rs), which is
the source; this file is generated from it.

## How signing and hashing use them

- **Transactions.** A transaction is a JSON object. Its signature covers the JSON text of the object without the `imza`
  (signature) field: keys, key order and values exactly as written. That is why the field names below cannot change.
- **Blocks.** The block hash is computed over a separate object with one-letter keys (`y`, `o`, `k`, `n`, `z`, `t`, `d`,
  `s`, `i`, and `v` for the finality records field `oylar` from `finalityV2Height` on), so block field names do not enter
  the hash. They are still the storage and exchange format.
- **Names of other networks.** Binding a name from another network signs a text with that network's wallet, so the text is
  fixed too.
- **Keys.** Mailbox keys and envelope keys are derived with fixed labels.

## Record kinds

Transaction kinds (`tur`, inside signed transactions: `para`, `isim`, `isim-niyet`, `devir`, `bag`, `deneme`, `denemeler`, `uye-ol`, `uye-cik`) and service record kinds
(`t` in `hizmet.jsonl`: `site`, `kutu`, `bag`, `bag-sil`, `mail`, `mail-gone`).

| Name | Meaning |
|---|---|
| `para` | transfer |
| `isim` | name registration |
| `isim-niyet` | name commitment (commit-reveal: hash of name, salt and sender, with a locked deposit) |
| `devir` | name transfer |
| `uye-ol` | become a finality member: lock the bond (from bondHeight on) |
| `uye-cik` | leave the finality members: start unbonding (from bondHeight on) |
| `bag` | bind a node identity to a reward address |
| `bag-sil` | remove a bind |
| `kutu` | mailbox announcement |
| `site` | site announcement |
| `deneme` | probe result (written by a prober; below `proberRecordHeight`) |
| `denemeler` | probe results of one round (written by a prober; from `proberRecordHeight` on) |

## Finality records

From `finalityV2Height` on a block may carry the field `oylar`: a non-empty array of finality records, hashed whole as key
`v` of the hash object (after `i`). Before that height a rules file with `finalityV2Height` refuses blocks that carry the field
(`oylar-height`); without the key the field is outside the hash and ignored, as before. Records are applied every `oy` first,
then every `kanit`, each in array order. The forms are exact (no other fields; every value a string):

- `{"tur":"oy","adres":<member>,"oy":<vote text>,"imza":<signature of the vote text>}`
- `{"tur":"kanit","adres":<member>,"oy1":<vote text>,"imza1":..,"oy2":<vote text>,"imza2":..}`

The vote text is `kilit2|<root>|<target height>|<target hash>|<source height>|<source hash>`: exactly six fields, heights in plain
decimal, hashes as 64 lowercase hex characters. `<root>` is the chain root, the `onceki` of the network's first block:
sha256 of `JJ ag <name>` on a named network, `0` on the unnamed one. A vote for another root is refused (`oy-root`), and so is evidence
with one (`kanit-root`); a block carrying either is invalid. A node also refuses to vote with a vote log that has an entry for another
root. Finality v2 has only been active on test networks, so the earlier text without the root is not accepted anywhere and
there is no transition.

`GET /votes-of?voter=<address>` returns the `oy` records a node holds for one voter, highest target first, at most 64. A node that
lost its vote log, or starts from a backup of it, reads its own votes back this way and from the blocks. It signs nothing until it
has a justified source above B + 2E, where B is the highest of: its stored blocks after the sync, the peers' tips (one whose blocks
nobody delivers counts at most 2E above the stored blocks), and the targets of its own votes found. A vote with its source at or above
another's target is neither a double nor a surrounding vote with it. This is a rule of the node, not of consensus (`src/votelog.rs`). B
is set once two peers have answered (the highest answer counts), or one after 10 minutes, with a warning in `/status`. If B + 2E is below
`finalityV2Height`, no vote can exist yet and the node votes as soon as B is set.

| Name | Meaning |
|---|---|
| `oy` | finality vote record (one signed vote) |
| `kanit` | slashing evidence record (two signed votes of one member) |

## Bonded membership

Before `bondHeight` is set, a network should run at least 5 members, run by at least 3 operators. This is a readiness gate, not a
consensus rule. The reason: a member restored without its newest votes is silent for at least 2E blocks (see `votes-of` above), and a set
needs more than 2/3 of its votes and at least `finalityMinMembers` (3) members. Measured with the finality rules (L = 2E; silent
until a block more than 2E above the restore is justified):

| Members | Restored at once | Finality |
|---|---|---|
| 3 | 1 | stops for good |
| 4 | 1 | goes on; the member votes again after 2E + 2 blocks |
| 4 | 2 | stops for good |
| 5 | 1 | goes on; votes again after 2E + 2 blocks |
| 5 or 6 | 2 | stalls, returns through RECOVERY; they vote again after about 3.2 to 4.1 E |
| 7 | 2 | goes on; votes again after 2E + 2 blocks |

"Stops for good" concerns finality only: blocks go on, and it ends when an operator steps in (README, "Restoring a node").


From `bondHeight` on (needs `finalityV2Height` at or below it) finality members put up a bond. Without the key nothing below applies.

- `uye-ol`: `{"tur":"uye-ol","gon":<identity>,"sira":..,"ucret":..,"imza":..}`. Locks exactly `bondAmount` from the sender's balance.
  The sender is the node identity that signs the votes. One bond per identity. Errors: `bond-exists`; `bond-excluded` for an identity
  with a `kanit` on the chain, which can never bond.
- `uye-cik`: the same fields. Starts unbonding; `bondUnbondBlocks` later, at the end of that block, the bond returns to the
  balance without another transaction. Errors: `no-bond`, `bond-unbonding`.
- Both pay a fee of at least `minFee` to the miner. On a named network they carry `ag` like every transaction.
- **Weight.** Every member counts as one, whatever the bond.
- **Entry.** A candidate needs a locked bond and a `mesaj` score of at least 0.6. A bond counts from the first epoch snapshot at or
  after its block.
- **Leaving.** A member that sent `uye-cik`, was slashed, or has no bond is out of the set at the next snapshot, outside the change
  limit. The limit still holds for joins and for leaves through score or inactivity. If many members leave at once, finality
  stops until the set has enough members that vote; it does not go on with members that have nothing at stake.
- **Time.** An identity that sends `uye-cik` in block h is a member up to h + 2E - 2 at the latest (the request right after a snapshot).
  The bond is locked until h + 4E at the earliest, so evidence always has at least W = 2E blocks after the last height of membership.
- **Slashing.** A `kanit` against an identity with a bond, locked or unbonding, is accepted whether or not the identity is in a set and
  whatever chain its votes were for. It takes `bondSlashBps` of the bond once: `bondSlashRewardBps` of that goes to the miner of the
  block (to the balance, not in `odeme`), the rest is burned. The rest of the bond unbonds normally, counted from the slash if the
  bond was locked. In the block in which a bond returns, evidence comes first. One block later it is too late by design: such
  evidence at most excludes the identity, under the membership condition that also holds without bonds.
- **Grace.** For `bondGraceEpochs` epochs after `bondHeight` scores alone decide the sets. At the first snapshot after that with at
  least `finalityMinMembers` bonded candidates the bond becomes necessary; with fewer, the grace goes on epoch by epoch, up to
  `bondGraceMax` epochs after `bondHeight`. Then it ends in any case, and a set that is too small finalizes nothing until enough members
  have bonded. The grace never comes back.
- **Supply.** Supply = balances + locked name deposits + bonds (locked and unbonding).
- **What a bond does not cover.** After its bond is back an identity can still sign votes for the old heights at which it was a
  member. A node that has seen a final block never follows a chain without it; a node that is new or was offline for longer than W
  needs a recent block from a source it trusts, as without bonds.
- **One identity on two networks.** Votes name the chain root, so honest votes on two networks are evidence on neither. This needs
  different network names: two networks with the same name, or two unnamed ones, have the same root.

## Probe work kinds

| Name | Meaning |
|---|---|
| `site` | site |
| `mail` | mail |
| `mesaj` | message |
| `isim` | name lookup |

## Prober records

Probers (rules keys `probers` and `proberSchedule`: the last entry at or below a height wins, before the first one `probers` applies; a key
listed twice counts once) write what they found into the chain. A result is: prober, node, work kind, good or failed. Below
`proberRecordHeight` every result is a transaction of its own, from that height on a prober writes all results of a round into one record.
Both pay no fee.

### Scores

Every result moves one score `p`, an IEEE 754 double, with exactly these operations in this order: `p = p * 0.9 + x`, where `x` is 0.1 for a good and
0.0 for a failed result. A score that does not exist yet starts at 0.5 from `scoreHeight` on, at 0.7 below it.

- Below `proberSetHeight` there is one score per work kind and node, for all probers together.
- From `proberSetHeight` on there is one per work kind, node and prober. The effective score of a node is the lower median over the probers allowed at the
  height: their values sorted, the one at index `(n - 1) / 2` rounded down, with the start value for a prober that has none. A node without a value of any
  allowed prober has no score.
- At the first such height, before the transactions of the block, every allowed prober gets the old single score of each node as its own. Later a prober that
  is new at a height (compared with the height before) gets, also before the transactions, the effective score of the height before for every node
  that has one. At the end of a block the values of probers that are not allowed at its height are removed.

A node counts for a share of the reward, and with `mesaj` as a finality candidate, with an effective score of at least 0.6.

### Single results (`deneme`), below `proberRecordHeight`

`{"tur":"deneme","gon":<prober>,"dugum":<node>,"is":<work kind>,"basari":<true|false>,"sira":<sequence number>,"ag":<network>,"imza":<signature>}`, with the
general rules for transactions (from `feeHeight` on at most 700 UTF-16 units, no other fields). From `proberRecordHeight` on this kind is invalid (`kind`).
There is no transition: single results that wait in a queue at that point can enter no block any more. The prober notices and sends their content in a record.

### Compact records (`denemeler`), from `proberRecordHeight` on

```json
{"tur":"denemeler","gon":"<prober>","liste":"<32 hex>","sonuc":"<2 hex per node>","yeni":"<90 hex per new node>","sira":17,"ag":"<network>","imza":"<128 hex>"}
```

**The list.** The state keeps a list of nodes for each prober. A node's number is its place in that list, from 0. Only the prober's own records
add to its list, so no prober can move or use up the numbers of another one, and two probers that meet a new node at the same time do not disturb each other.

| Field | Content |
|---|---|
| `gon` | address of the prober, 88 lower-case hex characters |
| `liste` | the list this record was written for, as it is before this record: the first 32 characters of the lower-case hex SHA-256 of `JJ dugum listesi\|` followed by all addresses of the list in order, without separators. A record signed for another list can so never give a result to the wrong node, for example after a reorg |
| `sonuc` | one byte per numbered node as two lower-case hex characters, from number 0 on. The last byte is not `00`; nodes behind it have no result. Empty if no numbered node has one |
| `yeni` | nodes that are not in the list: address and byte, 90 characters each, by ascending address, each address once. The byte is not `00`. Empty if there are none |
| `sira` | the prober's next sequence number, an integer without fraction or exponent |
| `ag` | the network's name; on a named network always present (also below `networkSigHeight`), on the unnamed one never |

The byte of a node: two bits per work kind, from the highest: `mesaj`, `site`, `mail`, `isim`. `00` not tested, `01` failed, `10` good, `11` is invalid. Example:
`mesaj` good, `site` failed, `mail` not tested, `isim` good is binary `10 01 00 10`, hex `92`.

**There is one way to write a record.** It is invalid (`format`) unless it has exactly these fields in exactly this order, with the types and forms above, at least one
result, and at most `2 * proberNodesMax + 2000` bytes as compact JSON (measured like a block, see Block size). The 700 characters of other transactions do not apply to it.

**Checks** (any failure makes the transaction, and a block with it, invalid; the order only decides which name is reported): the form (`format`), the network's name
(`network`), the sender is an allowed prober at the height (`unauthorized`), the signature (`sig`), the sequence number (`seq`), **no other record of this prober in the same
block** (`probe-twice`), `liste` fits the list, `sonuc` is not longer than it and no address of `yeni` is in it (`probe-list`), and with the new nodes the list has at most
`proberNodesMax` entries (`probe-full`; only checked if there are new nodes).

**Effect.** The same as single results of the prober, applied in this order: the numbered nodes by number, then the new ones as they stand in `yeni`; for each node
`mesaj`, `site`, `mail`, `isim`. Each result moves a score of its own, so the order does not change any value. New nodes are appended to
the list in the order of `yeni`.

**Nodes a prober has given up.** The state also keeps for each prober the number of its records (the first one is 1) and the height of the first, and for each node of its list the
height and the number of the prober's last record with a result for it, of any kind. After the results of a record of prober P, at height `h` and with number `c`, a node X leaves the list, and
**P's scores for X of all kinds are deleted**, when both hold, with X's remembered height `s` and number `n`:

- `h - s >= proberNodeIdle`, and
- `c - n >= proberNodeIdleRounds`: so many records of P, this one included, came after the last one with a result for X.

The other nodes move up and keep their order. This happens only with a record of P and only to P's own scores. A prober that is silent deletes nothing, however long, and after
its return nothing goes before it has written that many records.

P can have scores for nodes that never came into its list: from single results below `proberRecordHeight`, or copied when it joined. They count as last tested in
P's first record: with the first record of P for which `h - first height >= proberNodeIdle` and `c - 1 >= proberNodeIdleRounds`, all scores of P for nodes that are not in its list
(after the step above) are deleted. That is needed once; afterwards P has scores only for nodes of its list.

What a deletion means for the effective score follows from "Scores": P counts with the start value 0.5 for X as long as another allowed prober has a score for it. When nobody has one,
X has no effective score and no entry in the state. 0.5 is below 0.6, so a deletion can take a node out of the members and the reward, and can never bring one in. The
payouts of a block come from the state of its parent, so the share ends with the block after the deletion. A node that is tested again starts at 0.5.

**Order of events in a block at height h:**

1. Scores of probers that are new at `h` (above).
2. The transactions; with each record its results, its new nodes, then what its prober has given up.
3. Lists (with their counts) and scores of probers that are not allowed at `h` are removed. A prober that comes back starts with an empty list.

**Limits.** With the default of 5000 nodes a record has at most 12,000 bytes: 5000 numbered nodes (10,349 bytes), or about 129 new ones. A prober that starts
with more new nodes needs several blocks for its first round. The lists hold at most `proberNodesMax` entries per allowed prober.

**Rules that go with the key.** The rules are refused unless `proberSetHeight` is at or below `proberRecordHeight`, and, at every height where `blockLimitHeight` is in force,
the largest records of all allowed probers together are at most a quarter of `blockMaxBytes`. `strictBlockHeight` is not needed: the records are signed as a whole.

**Relay** (node behaviour, not a block validity rule). A record is taken into the queue also when the queue is full, and nothing pushes it out. Per prober only one can wait,
because a second one cannot enter the same block. A node reads `POST /tx` bodies of up to 48 KB for it; for any other transaction the limit stays 8 KB. Records that a reorg takes out of several blocks all stay in the queue.

`GET /probe-list/<address>` (main and public port) tells a prober what it needs for its next record:

| Field | Meaning |
|---|---|
| `height` | height of the next block; everything below is for that block |
| `compact` | it takes records (true) or single results (false) |
| `mined` | the prober's next sequence number in the chain |
| `waiting` | how many of its transactions wait in this node's queue |
| `nodesMax` | `proberNodesMax` |
| `nodes` | the prober's list, by number |

The prober does not have to trust this answer: a record for a wrong list is refused by the chain.

## Signed, hashed and derivation texts

| Name | Meaning |
|---|---|
| `jj-checkpoint 1\nnetwork {}\nrules {}\nheight {}\nblock {}\ndate {}\n` | signed checkpoint (see "Known networks and the entry checkpoint") |
| `JJ site imzasi\nsite: {}\n{}` | site manifest signature text |
| `JJ baglama\nisim: {}\nadres: {}\nzaman: {}` | name-bridge binding text, signed by an external wallet (Ethereum, Solana) |
| `JJ ag {}` | root hash input of a named network |
| `kilit\|{}` | finality vote text, signed by a finality member |
| `kilit2\|{}\|{}\|{}\|{}\|{}` | finality v2 vote text (chain root, target height, target hash, source height, source hash), signed by a member |
| `JJ dugum listesi\|{}` | digest input of a prober's node list (see "Prober records") |
| `JJ RandomX tohum 0` | RandomX key of the first epoch |
| `jj posta kutusu` | HMAC label that derives a mailbox key from the seed |
| `jj-zarf` | HKDF label of the envelope key |
| `jj-mail\|{}` | mail tag input |
| `jj mailbox epoch` | HMAC label that derives an epoch mailbox key from the seed (input: `<account>\|<epoch>`) |
| `jj-mail-day\|{}\|{}` | daily mail tag input of an epoch mailbox (mailbox key, UNIX day) |
| `jj-mesaj\|{}\|{}` | message tag input |
| `JJ noise static\n{}\n{}` | node-to-node transport: the node identity signs (network root, Noise static public key hex) |
| `jj-noise/1\|{}` | node-to-node transport: Noise prologue (network root); also the HTTP Upgrade token `jj-noise/1` |

## Work-stamp inputs

| Name | Meaning |
|---|---|
| `kutu\|{}` | mailbox announcement stamp |
| `mail\|{}\|{}` | mail stamp |
| `zarf\|{}\|{}` | envelope stamp |

## Envelope plaintext (padding)

A mail or message envelope keeps its four fields (`gecici`, `iv`, `etiket`, `icerik`); no field marks the version. The
version is the first byte of the encrypted plaintext, so only the recipient sees it:

| Form | Plaintext |
|---|---|
| older (unpadded) | the UTF-8 text itself |
| format 1 (padded) | `0xFF`, `0x01`, text length (u32 big-endian), the UTF-8 text, zero bytes up to the padded size |

`0xFF` never starts UTF-8 text, so the two forms cannot be confused. The padded size is the smallest of 256 B, 1 KB, 4 KB,
16 KB, 64 KB, then multiples of 64 KB, that holds the 6-byte header and the text, capped at the kind's envelope limit
(mail 200,000 bytes, message 10,000 bytes). The opener refuses an unknown format byte, a length past the end, a non-zero
padding byte and text that is not UTF-8; it does not check the bucket. Bucket sizes and the envelope limits are wallet and
node settings (`wallet::Padding`, node `--mail-envelope-max` / `--message-envelope-max`), not consensus parameters:
envelopes never enter the chain. A wallet older than format 1 cannot open a padded envelope.

## Epoch mailboxes and capabilities

A mailbox manifest body may carry `caps`: a list of at most 8 short names (1-16 lower-case letters or digits). An older manifest
without it still verifies, and an older node stores and relays a manifest with it unchanged (the field is inside the signed body).

| Capability | Meaning for a sender |
|---|---|
| `epoch1` | `kutu` is the current epoch key; file mail under the daily tag `jj-mail-day\|<kutu>\|<day>` (day = UNIX ms / 86,400,000) |
| `pad1` | the recipient opens padding format 1: pad, whatever the sender's local default |

Without `caps` the sender seals to `kutu` with the constant tag `jj-mail|<kutu>` and pads only if its own default says so.
Messages keep their daily tag `jj-mesaj|<kutu>|<day>`.

- **Epoch key.** HMAC-SHA512 with the label `jj mailbox epoch` over the seed and `<account>|<epoch>`, first 32 bytes as an
  X25519 key; epoch = UNIX ms / 30 days. The epoch length is a wallet setting (`EPOCH_MS`): senders take the key from the
  manifest and never compute an epoch. 30 days because nodes keep mail 30 days, so at most two epoch keys are live and a reader
  polls at most two; each epoch costs one stamped manifest on every node; and a leaked device key exposes at most one epoch
  plus the retention period.
- **Reader.** The wallet announces the current epoch key at the start of each epoch. It reads the daily tags of each held epoch
  key over the days the nodes still keep, plus the constant tag of each epoch key (older senders), plus the constant tag of the
  old `jj posta kutusu` key with the old key. Old mailboxes and old tags keep working.
- **Deleting old keys.** A device holding epoch keys deletes an epoch's key once the epoch ended more than the retention period
  ago (`KEY_RETENTION_MS`, 30 days, a wallet setting) and its mail was fetched after that point.
- **Honest note.** The epoch keys are derived from the seed. A wallet restored from its 24 words re-derives every past epoch
  key and opens old mail that nodes or anyone else kept. So there is NO forward secrecy against a seed leak, only against a
  leak of the epoch keys a device holds. The daily tag is derived from the public epoch key, so anyone who reads the manifest
  can compute it; it only stops one tag from naming a mailbox for its whole life. Real forward secrecy (one-time prekeys) and
  tags no outsider can link are later steps.

## Wallet gateway (used by published pages)

| Name | Meaning |
|---|---|
| `/.jj/cuzdan` | wallet requests (POST) and results (GET /<no>) |
| `/.jj/cuzdan.js` | page-side helper script |
| `/.jj/imza` | verify a signature |
| `/.jj/ag` | network info |

| Name | Meaning |
|---|---|
| `istek` | ask the wallet for a job |
| `dogrula` | verify a signature |

| Name | Meaning |
|---|---|
| `bekliyor` | waiting |
| `tamam` | done |
| `red` | rejected |
| `yok` | unknown request |
| `reddedildi` | rejected by the user |
| `kaynak` | bad origin |
| `site-yok` | no site |
| `bozuk` | malformed |
| `is` | unknown job |
| `odeme` | bad payment |
| `imza-metni` | bad text to sign |
| `cok-istek` | too many requests |
| `yol` | unknown path |
| `zaman-asimi` | timed out |
| `anahtar` | bad wallet key |

## Data-directory files

| Name | Meaning |
|---|---|
| `zincir.jsonl` | chain: one block per line, in the order they were accepted, side branches included. A running node reads old blocks from it (`src/blocks.rs`), so it must not be edited or replaced while the node runs |
| `zincir.jsonl.left-<height>` | the blocks, from that height on, of a branch the node gave up because it does not contain the entry checkpoint |
| `join.json` | the entry checkpoint, the decision to start without one, node options kept by `jjnet setup`, and the branch given up for the checkpoint (`{ checkpoint: { height, hash }, fromGenesis, node: { port, peers, mine }, left }`) |
| `zincir.jsonl.torn-<offset>` | a half-written last line cut off the chain file after a crash (the newest 5) |
| `zincir.jsonl.damaged` | a damaged chain file put aside by `jjnet repair-chain` |
| `kilit.json` | latest finality proof |
| `oy-kaydi.jsonl` | finality v2 vote log: every vote the node signed, fsynced before it is sent |
| `vote-log-marker.json` | count and hash of the vote log this node wrote last (`{ address, count, hash, seen, state, why, floor }`); never in a backup |
| `verified-chain.json` | which first part of the chain file this node has verified (`{ bytes, sha256, refused, mac }`, keyed with its identity); never in a backup |
| `hizmet.jsonl.torn-<offset>` | a half-written last record cut off after a crash; the same for zarflar.jsonl |
| `hizmet.jsonl.damaged` | a record file with damaged lines, put aside when its whole lines were taken over; the same for zarflar.jsonl |
| `finality-halt.json` | a CONFLICTING FINALITY halt, and the operator's decision about it |
| `oy-kaydi.jsonl.torn-<offset>` | a half-written last line cut off the vote log after a crash |
| `noise-key.json` | node-to-node transport: the node's Noise static key (`{ secret }`) |
| `peer-ids.json` | node-to-node transport: pinned peers (URL -> identity, identity -> Noise static key, last contact) |
| `kimlik.json` | node identity key |
| `hizmet.jsonl` | sites, mailboxes, mail, binds. A start takes out what is no longer needed, if that is worth it (`src/node/service_file.rs`); lines of an unknown kind stay. `{ t: "mail-gone", ids }` holds the identities of expired mail: SHA-256 of `<tag>\|<envelope>`, the envelope as JSON with only `gecici`, `iv`, `etiket`, `icerik`, in this order, in hex |
| `zarflar.jsonl` | message envelopes |
| `saat.json` | clock correction |
| `dosya` | site files (directory) |
| `kapi-anahtari.txt` | wallet gateway key |
| `cuzdan.json` | keystore |
| `cuzdan-parola-unutuldu.json` | old keystore kept after a restore |
| `deneyici.json` | prober key |
| `bekci.json` | supervisor config |
| `bekci.txt` | supervisor log |
| `kazici.txt` | mining node log |
| `zincir` | default data directory of the node |

## Supervisor config (`bekci.json`)

| Name | Meaning |
|---|---|
| `kapi` | control port |
| `yedek` | daily backup on/off |
| `isler` | jobs |
| `ad` | job name |
| `komut` | program |
| `arg` | arguments |
| `kayit` | log file |
| `bekle` | restart delay |
| `nabiz` | heartbeat URL |
| `@jjag` | placeholder: this program |
| `@veri` | placeholder: the data directory |

## JSON field names

These names are used in transaction and block bodies, data files, the keystore, messages between nodes and the HTTP API.

| Name | Meaning |
|---|---|
| `ad` | name |
| `bos` | free |
| `fiyat` | price |
| `kazmaGucu` | mining power |
| `kazanAdresSon1000` | miner addresses of the last 1000 blocks |
| `adres` | address |
| `adresKutu` | address's mailbox |
| `adresler` | addresses |
| `agSaati` | network clock |
| `al` | to (recipient) |
| `alici` | recipient |
| `aliciJj` | recipient's JJ address |
| `anahtar` | key |
| `arz` | supply |
| `askida` | suspended |
| `bag` | bind (node identity to reward address) |
| `bagSayisi` | bind count |
| `bakiye` | balance |
| `basari` | success |
| `basilan` | minted |
| `bekle` | wait (supervisor job) |
| `bekleyen` | pending |
| `bekleyenIslem` | pending tx count |
| `bekliyor` | waiting |
| `beyan` | manifest |
| `bicim` | format |
| `bilinenEs` | known peer count |
| `birim` | unit |
| `bitis` | expiry |
| `blok` | block |
| `blokAraligi` | block interval |
| `boy` | size / height |
| `bozuk` | broken |
| `damga` | work stamp |
| `deneme` | probe |
| `denemeIslemi` | probe tx count |
| `depozito` | deposit (locked by a name commitment) |
| `ekSureSonu` | last height of a name's grace period |
| `disIsim` | external name |
| `dolgu` | padding |
| `dosya` | file |
| `dosyalar` | files |
| `dugum` | node |
| `duranMail` | stored mail count |
| `duranMesaj` | stored message count |
| `durum` | state / status |
| `eksik` | missing |
| `esSayisi` | peer count |
| `etiket` | tag |
| `fark` | difference |
| `gecerli` | valid |
| `gecici` | temporary |
| `gelen` | incoming |
| `gercekIslem` | real tx count |
| `gerekenIs` | required work |
| `giden` | outgoing |
| `gizli` | secret |
| `gon` | from (sender) |
| `govde` | body |
| `gun` | day |
| `gunler` | days |
| `hata` | error |
| `hepsi` | all |
| `hesap` | account |
| `ic` | inner |
| `icerik` | content |
| `imza` | signature |
| `imza1` | signature of the first vote of a kanit record |
| `imza2` | signature of the second vote of a kanit record |
| `imzalar` | signatures |
| `imzalayan` | signer |
| `imzaTamam` | signature valid |
| `is` | work |
| `isim` | name |
| `isimler` | names |
| `isimSayisi` | name count |
| `islem` | tx |
| `islemTurleri` | tx kinds |
| `isler` | jobs |
| `istek` | request |
| `iv` | iv |
| `jj` | JJ address |
| `kabul` | accepted |
| `kalan` | remaining |
| `kapi` | gateway port |
| `kasa` | keystore |
| `kayit` | log / record |
| `kaynak` | source |
| `kazan` | miner |
| `kazanAdres` | miner address |
| `kazanAdresSon1000` | miner addresses of the last 1000 blocks |
| `kazdigi` | mined count |
| `kazmaGucu` | mining power |
| `kdf` | key derivation |
| `kelimeGecerli` | mnemonic valid |
| `kelimeler` | mnemonic |
| `kesin` | confirmed |
| `kesinOdul` | confirmed reward |
| `kilit` | finality |
| `kilitEnAz` | finality minimum |
| `kilitUyesi` | finality member |
| `kilitYuksekligi` | finalized height |
| `kimden` | from |
| `kimdenAd` | sender name |
| `kimdenJj` | sender JJ address |
| `kime` | to |
| `kimlik` | identity |
| `komut` | command |
| `konu` | subject |
| `kopru` | bridge |
| `kova` | bucket |
| `kural` | rules |
| `kutu` | mailbox |
| `id` | node-to-node transport binding: the node identity address |
| `sig` | node-to-node transport binding: the identity's signature over the Noise static key |
| `caps` | capabilities a mailbox manifest announces: "epoch1" epoch keys and daily mail tags, "pad1" padding format 1 (optional) |
| `mailEtiketi` | mail tag |
| `maili` | the mail |
| `mailler` | mails |
| `mailSayisi` | mail count |
| `mesaj` | message |
| `mesajEtiketi` | message tag |
| `mesaji` | the message |
| `metin` | text |
| `miktar` | amount |
| `nabiz` | heartbeat URL |
| `neden` | reason |
| `nonce` | nonce |
| `odeme` | payouts |
| `odul` | reward |
| `odulAdres` | reward address |
| `onceki` | previous block |
| `ozet` | hash |
| `ozetler` | hashes |
| `para` | transfer |
| `parola` | password |
| `postaKutusu` | mailbox |
| `puan` | score |
| `red` | rejected |
| `ret` | rejected |
| `saat` | clock |
| `saatFarki` | clock difference |
| `sahip` | owner |
| `sec` | selection |
| `sifre` | ciphertext |
| `sinir` | limit |
| `sira` | sequence number |
| `siteIstek` | site request |
| `siteSayisi` | site count |
| `sonBloklar` | last blocks |
| `sonIsim` | last name |
| `sonuc` | result |
| `sonZaman` | last block time |
| `surum` | version |
| `t` | time |
| `tamam` | ok |
| `tepe` | tip |
| `tohum` | seed |
| `toplamIs` | total work |
| `toplamUcret` | total fees |
| `trafik` | traffic |
| `tur` | kind |
| `oy` | vote text of an oy record |
| `oy1` | first vote text of a kanit record |
| `oy2` | second vote text of a kanit record |
| `oylar` | finality records of a block (oy and kanit), from finalityV2Height on; hashed as v |
| `tuz` | salt |
| `txler` | transactions |
| `ucret` | fee |
| `uret` | generate |
| `ust` | parent |
| `uye` | member |
| `veri` | data |
| `yakilan` | burned |
| `yedek` | backup |
| `yetki` | authorization |
| `yok` | none |
| `yol` | path |
| `yukseklik` | height |
| `zaman` | time |
| `zarf` | envelope |
| `zincir` | chain |
| `zorluk` | difficulty |

## Rules file

`rules.json` uses English keys. A data directory from before the rename has `kural.json`. The node converts it once
at startup and leaves the old file in place:

| Name | Meaning |
|---|---|
| `zamanliBoy` | timedHeight |
| `blokSuresi` | blockTime |
| `pencere` | window |
| `ilkIs` | initialWork |
| `puanBoyu` | scoreHeight |
| `ucretBoyu` | feeHeight |
| `enAzUcret` | minFee |
| `devirBoyu` | transferHeight |
| `zamanBoyu` | timeHeight |
| `ileriSinir` | futureLimit |
| `randomxBoyu` | randomxHeight |
| `randomxSurum` | randomxVersion |
| `randomxDonem` | randomxEpoch |
| `randomxGecikme` | randomxLag |
| `randomxIlkIs` | randomxInitialWork |
| `kilitUyeleri` | finalityMembers |
| `kilitEnAz` | finalityMin |
| `durumDerinligi` | stateDepth |
| `agImzaBoyu` | networkSigHeight |
| `deneyiciler` | probers |
| `ag` | network |

Rules keys that are not consensus parameters:

| Key | Meaning |
|---|---|
| `p2pEncryption` | default node-to-node transport mode (`off`, `prefer`, `require`); written as `require` by a new network |

`minFee` (100000 units, 0.001 JJ, if the key is missing) is a minimum for the sender, and wallets read it from a node's `/rules`.
That answer is not proven, so a wallet should not sign any fee it names. The wallet in this repository pays up to 10 times the standard
minimum (`wallet_cli::FEE_CAP`, 1000000 units, 0.01 JJ) without asking. Above that the user has to accept the fee. This is a wallet
setting, not a consensus rule: a network may set a higher `minFee`.

### Where a node's rules come from

The rules decide what is valid, so **they reach a node through a release or through a file the operator puts in place, never
unchecked over the wire** (`src/rules.rs`). A rules change means a new `rules.json` in the data directory and a restart.

A node starts with, in this order:

1. `rules.json` in its data directory. A broken file refuses the start. With `--rules-hash` the file must match it.
2. `--rules-hash <hash>`: the node asks its peers for `/rules`, takes only rules with exactly this hash, and writes them to
   `rules.json`. The connection may be plain, because the hash checks the content.
3. A new data directory with `--block-time`: the options make the rules of a new chain. No peer is asked.

Otherwise a node given `--network`, or whose peers serve the rules of a network made by this software, does not start
(`RULES MISSING`). `--network` alone is not enough: it fixes the network root, not the rules. A data directory that has a chain but no
`rules.json` does not start either, whatever a peer serves, unless `--rules-hash` is given.

**Canonical form and hash.** The canonical form is the rules object as compact JSON, by the rule that measures a block (see
Block size): no spaces, keys in the order the file carries them, non-ASCII characters as UTF-8, integers in plain decimal. It is
what `serde_json::Value::to_string` produces. The hash is the SHA-256 of these bytes, in lower-case hex. White space in the file
does not change it; key order does. The node prints it at start (`rules hash: ...`) and shows it in `/status` as `rulesHash`.

**Peers.** A peer's `/rules` is only compared with the node's own, as both apply at the node's current tip:

- **In force:** every key without a height, every key ending in `Height` whose value is at or below the tip, and every entry of
  `params` and `proberSchedule` (any key ending in `Schedule`) whose `height` is at or below the tip. A difference here drops the
  peer and is logged (`PEER REMOVED (other rules)` or `(other network)`).
- **Announced:** heights and entries above the tip. A difference only here keeps the peer. It is logged once per peer and shown in
  `/status` `peerWarnings`: `peer announces rules from height H that this node does not have`, or the reverse, `this node has
  rules from height H that the peer does not announce`.

The comparison is repeated as the tip advances. Once the tip reaches H, the same difference is in force and drops the peer.

**Planned changes.** This lets operators install a change one by one while the network stays connected. **At H the two sides
diverge by design: every operator must upgrade before H.** A node that has not is on its own chain from H on, and the upgraded
nodes drop it. A change that also adds or alters a key without a height (for example `minFee`, `futureLimit` or
`randomxVersion`) is in force at once and drops peers at once, whatever height goes with it.

**The legacy network is the weaker mode.** There is no public network. A private chain run by the author exists and its history is
intended to continue as the main network, which is why the data formats are frozen. It has only ever run on private machines. It is
from before named networks and has neither `network` nor `p2pEncryption` in its rules. It works as before: its nodes run in `prefer`, a new one may join with `--peers` alone and then
takes rules of that shape from a peer over plain HTTP, unchecked, and between two legacy nodes only the network name is
compared. Someone on the path can give such a joining node other legacy-shaped rules. `--rules-hash` or a rules file closes this
there too. A node given `--network` never takes this path.

### Known networks and the entry checkpoint

Node behaviour, not a block validity rule (`src/join.rs`, `src/pin.rs`). The rules hash of no network changes.

**The list** (`assets/networks.json`) is part of the program: `name`, `label`, `state`, `rulesHash`, `seeds`, `checkpoint`. No option, environment variable
or file adds to it. It is empty today. `--join <name>` uses the entry's rules hash as `--rules-hash` and asks its seeds for the rules after the `--peers`.
A network is recognised by its rules hash, however the node got the rules; its seeds are then added to those of the rules.

**A checkpoint file** is the signed text, six lines ending in `\n`, and directly after it the SSH signature block of `ssh-keygen -Y sign` (SSHSIG
version 1, `ssh-ed25519`, SHA-512 or SHA-256, namespace `jj-checkpoint`). `block` is a final block of the network, `height` its height, `date` the UTC day of
the signature. The text has one spelling only. It is accepted from the checkpoint keys built into the program (`CHECKPOINT_KEYS`). Release keys (`RELEASE_KEYS`) are a
list of their own: a signature of one of them counts only if the key stands in both. Both lists are empty, so no checkpoint is accepted yet.

**First start.** With no chain in the data directory and the rules of a listed network, the node starts only with a valid checkpoint (from the list
or `--checkpoint-file`, or the one in `join.json`) or with `--trust-peers-from-genesis`. Rules that name a listed network but have another hash are refused.
A bad `--checkpoint-file` refuses the start in every case. The highest checkpoint counts; two with different blocks at one height refuse the start. One older
than 30 days counts, with a warning that says to get a newer release or checkpoint. Nodes that have a chain, and networks that are not in the list, start as before.

**The entry checkpoint C** is a rule of admission in front of the fork choice, with or without finality v2:

- While C is not stored, a block at or below its height is taken only if it is C or one of its ancestors. Which blocks these are follows from the
  hashes: the sync loads a peer's chain from its tip downward and hands nothing on unless C is in it, at the signed height.
- Once C is stored, no other block at or below its height is taken. So every chain that reaches C's height contains C.
- The same holds for a whole branch from a deep resync (`Chain::attach`), and for the blocks of the chain file at start.
- A peer whose chain, asked for by this node, has another block there is dropped until a restart. A block that somebody pushes cannot cause that.
- The node does not mine before C is stored. `/status` shows `entryCheckpoint`: `{ height, hash, reached }`.
- A chain file from before C was known is loaded as it is. If its chain reaches C's height without C, the node does not start (`CHECKPOINT CONFLICT`). If it ends
  below, the node goes on to C; when C arrives, a branch that does not lead to it ends, also one that the old finality rule or finality v2 had made final.
  With finality v2, a fork too deep for the ordinary sync is loaded by a deep resync, as one ordered by the operator. Without finality v2 such a
  node has to start again without its chain file.

**A branch that was left.** When C arrives and the node had followed a branch without it, or a start finds such a branch in the chain file that has more work than C's
chain there, the node logs `BRANCH LEFT`, and `/status` `entryCheckpoint` gets `left`: `{ height, tip, after, blocks, why, file }` (highest block, last common
block, number of blocks). It stays there over restarts. The blocks move to `zincir.jsonl.left-<after + 1>`, which is on disk before they leave the chain file. Lighter
side branches stay in the chain file and are passed over.

`--finality-checkpoint` is another thing: it decides between branches above a fork that the node has loaded, and excludes nothing until its block is there. Both
can be given. The entry checkpoint comes first: a block named by `--finality-checkpoint` that lies on a chain without it is never followed.

## Peer selection

Node settings only; no consensus effect (`src/peers.rs`).

- **Outgoing** peers are the ones the node chose: `--peers`, anchors, addresses read from a peer's `/peers` (first 20), and seeds.
  The node keeps at least 8 when it can find them (`--min-outgoing`), at most 16 found ones (`--max-outgoing`). Found ones come
  from distinct network groups: /16 for IPv4, /32 for IPv6. A loopback, private or link-local address is its own group
  (per address). `--peer-groups 0` turns the group rule off. `--peers` entries are always kept and are exempt from the group rule.
- **Incoming** peers announced themselves (`kimden` in a POST). They are polled and sent blocks like any peer, but have their
  own slots (`--max-incoming`, 16) and never fill or block an outgoing slot.
- **Anchors.** `anchors.json` in the data directory holds the 2 outgoing peers that answered most recently; on restart they
  are tried first.
- **Seeds.** The rules key `seeds` (an array of `http://host:port`) and the `--seeds a,b` option. Nothing is built in. Seeds are
  tried whenever the node has fewer outgoing peers than the minimum.
- A found peer that has not answered for 10 min (`--peer-drop <s>`) is dropped.
- **Warnings.** `/status` has `peerWarnings` (absent when empty), and the log has `PEER WARNING`, when no new block has arrived
  for `--stall-warn <s>` (default: 30 block times, at least 10 min), or when 2 or more outgoing peers are all in one group.
- **Finals claimed by peers** (`src/final_claims.rs`; only with finality v2 active at the tip). `/tip` then also has `final`:
  `{ height, hash }`, the node's highest final. A peer whose claim conflicts with this node's highest final, or stays above it while this
  node's final has not moved for 5 block times (at least 2 min), is named in `peerWarnings`, in the log (at most once an hour per
  peer and kind) and in `/status` `finalityV2.unverifiedFinals` (`peer`, `identity`, `height`, `hash`, `kind`, `since`). A claim is not
  proof: it never halts the node or changes its tip or votes.
- `--discovery 0` (tests) keeps the old behaviour: exactly `--peers`, no anchors, no seeds, no announcements.

## What a node checks before it keeps and passes on

Node behaviour only; no consensus effect.

- **Finality signatures, v1** (`POST /finality`, and `/finality-votes` of peers). A signature for a block the node has is kept and passed on
  only if the signer is a member for that block (message score in the state before the block at or above the threshold) and the signature
  over `kilit|<hash>` is valid. If the block is not there yet, a valid signature waits and is judged when the block arrives; until then
  it is not passed on. Waiting signatures are limited (`src/early_sigs.rs`): members at the node's tip have room of their own, for 64
  missing blocks each; all other addresses share room for 128 blocks with 128 signatures each, oldest block out first. A signature that
  found no room comes back with `/finality-votes` once its block is final.
- **Time of mail and messages.** With `kimden` (node to node) `zaman` is the time the record was first seen, so its lifetime (30 days for
  mail, 7 for messages) does not start again at every node. A time later than the receiving node's clock becomes the time of arrival;
  a record past its lifetime is refused (`expired`). Without `kimden` the node sets the time itself. The time is not part of what makes
  two copies the same record (tag and envelope are), so nodes may hold different times for one mail. A mail in `hizmet.jsonl` with a
  future time gets the time of the first start that finds it, as a second line for the same mail; the corrected line counts.
- **Expired mail** is remembered by its identity for good. The stamp of a mail has no time in it, so a copy sent again later, by a peer or anyone
  else, would otherwise count as new. `hizmet.jsonl` keeps the whole mail until it has expired by the node's clock and by the time of its newest
  block, and after the next cleaning only the identity. On a chain without block times expired mail stays in the file.
  Expired messages leave `zarflar.jsonl` at a start under the same two conditions, and no identity is kept.

## Balance of one address

`GET /balance/<address>`, on the main and the public port. `<address>` is the 88-digit hex form (as in `/seq/<address>`); anything else
gets 400 `{ "hata": "address" }`. The answer is below 400 bytes whatever the number of addresses:

| Field | Meaning |
|---|---|
| `yukseklik` | height of the node's tip |
| `bakiye` | balance at the tip; 0 for an address without an entry |
| `sira` | next sequence number, the node's waiting transactions counted (as in `/seq/<address>`) |
| `kilitYuksekligi` | height of the last final block, the same number as `yukseklik` in `/confirmed`. With finality v2 the highest block marked `kilit`; a RECOVERY final does not count. 0 (v2: null) if there is none |
| `kesin` | balance in the state of that block; 0 for an address without an entry there; null if there is no such state: nothing is final yet, or the final block is so far back that its state is no longer kept |

`kesin` can be above `bakiye` (JJ spent since). Once finality v2 has started, `kilitYuksekligi` in `/status` stays at the last v1 final.

`/status` and `/confirmed` still list the balances of all addresses (`bakiye`), about 100 bytes each. **A later release takes this list out
of both on the public port.** Programs that read the balance of known addresses should use `/balance/<address>` now; older nodes answer 404
(403 on their public port).

## Web pages and the main port

The main port is bound to 127.0.0.1, but a page in a browser on the same computer can send requests to it. The node therefore:

- refuses (403) every `POST` that carries an `Origin` or `Referer` header, whatever the path. Programs, peers and the wallet send neither. The
  one exception is `/bind` from the node's own bridge page (`/bridge`): both headers must name the host the request was sent to;
- sends no `access-control-allow-origin` with `/status`, `/confirmed`, `/balance/<address>` and `/wallet-requests`, so a page of another origin
  cannot read them. `/balance` is among them for every address: a rule for the operator's own address alone would tell a page which one that is;
- refuses (403) these reads, and the `/bind` exception, when the `Host` header is a name that could be someone else's, pointed at this
  computer (DNS rebinding). Accepted: an IP address, `localhost`, `<name>.localhost`, the name in `--address`, or no `Host` at all.

Other reads hold public network data and keep `access-control-allow-origin: *`. The site gateway has its own rule (a site's request must
come from that site's page), and the public port serves anyone, without `access-control-allow-origin` on `/status`,
`/confirmed` and `/balance/<address>`.

## Node-to-node transport (Noise)

Transport only; no consensus effect (`src/p2p.rs`).

- **Pattern.** `Noise_XX_25519_ChaChaPoly_SHA256` (snow 0.10.3) and nothing else: no negotiation. Prologue
  `jj-noise/1|<network root hash>`, so nodes of different networks fail the handshake.
- **Upgrade on the same port.**
  - The initiator sends `GET /p2p HTTP/1.1` with `Connection: Upgrade` and `Upgrade: jj-noise/1`.
  - A node with encryption answers `101 Switching Protocols` (same Upgrade header), and the handshake follows on that socket.
  - An older node, or one run with `--p2p-encryption off`, answers 404 on its main port and 403 on its public port. A node
    still opening answers 503 and a busy one 429. Only 404 and 403 are taken as "old".
  - `/p2p` works on the public port; the wallet gateway port never upgrades.
- **Binding.** The identity (`kimlik.json`) signs `JJ noise static\n<root>\n<static public key hex>`. `{ "id", "sig" }` is the
  payload of handshake messages 2 and 3, at most 512 bytes. It is checked against the static key the handshake proved, so a
  copied binding or one for another network is refused.
- **Frames.** Every frame is a 2-byte big-endian length plus its bytes:
  - at most 65,535 bytes per frame;
  - handshake messages at most 1,024 bytes, and the whole handshake within 5 s;
  - after the handshake, one plain HTTP/1.0 request, then its response, each as data frames (at most 65,519 plaintext
    bytes each) ended by an empty frame;
  - request at most 10 MB, response at most 32 MB;
  - both sides rekey (Noise REKEY) every 64 frames in each direction;
  - one request per connection, as with plain HTTP.
- **Modes.** `--p2p-encryption off|prefer|require`; otherwise the rules key `p2pEncryption`; otherwise `prefer`.
  - A network created by this binary writes `"p2pEncryption": "require"` into its rules. Test networks are created that way.
  - `prefer` exists only for the legacy network, whose rules predate the key, during migration.
  - A `--p2p-encryption` value weaker than the rules is allowed (tests, rollback) but logged as `P2P ENCRYPTION WEAKENED`.
  - `off`: plain only, and `/p2p` is answered like an old node.
  - `prefer`: an old peer (it answered 404 or 403 to `/p2p`) is used in plain and remembered as plain for 1 hour.
    **Known weakness:** under `prefer`, an active attacker who answers 404 in place of a peer this node has never completed a
    handshake with gets plain HTTP to it. Once a handshake has succeeded, the peer is pinned and a 404 from it is refused
    (`downgrade`).
  - `require`: an old peer is refused, and dropped from the peer list. A pinned peer that answers like an old one is refused
    (`downgrade`) but stays in the list. A plain request is served as a client (reads, wallet
    POSTs), but its `kimden` never makes it a peer.
  - In every mode, a handshake that starts but fails never falls back to plain.
- **Pins.** After a handshake the node pins URL -> identity and identity -> static key in `peer-ids.json`, which survives
  restarts. `--peers <identity>@http://host:port` pins up front.
  - A known identity showing another static key is refused (`static-key-changed`). Another identity at a pinned URL is
    refused (`identity-mismatch`). Both are logged as `P2P REFUSED`.
  - A pin with no successful contact for 30 days is forgotten.
  - **No key rotation in v1.** A node that loses `noise-key.json` gets a new static key, and its peers refuse it until they
    delete its entries from their `peer-ids.json`, or until 30 days pass.
- **Plain on purpose.**
  - The wallet gateway port and every browser or wallet request, which are clients, not peers.
  - The network check, when the encrypted `GET /rules` fails and the peer is not pinned: a client-style plain read, because a
    node of another network cannot complete our handshake. The answer is only compared, never adopted. For a pinned peer only
    the encrypted answer counts, so blocking Noise and faking a plain answer cannot get it dropped.
  - The `GET /rules` of a node joining with `--rules-hash`: the handshake needs the network root, which follows from the rules.
    The answer is taken only if it has that hash. (Legacy network: see "Where a node's rules come from".)

  Every other request to a peer goes through `src/node/peer_http.rs`, which sends nothing before the transport is set up.
- **`/status` `p2p`.** `{ mode, encrypted, plain, refused }`: counts of encrypted requests, plain fallbacks and refusals.

## Block size

From `blockLimitHeight` on, a block may hold at most `blockMaxTxs` transactions (default 1000), and its size is at most `blockMaxBytes` bytes (default 1,000,000; see Parameters). The size
is the length in bytes of the block object as compact JSON:
- no spaces;
- object keys in the order the block carries them;
- strings escaped as JSON requires, non-ASCII characters written as UTF-8 bytes (not `\u` escapes);
- integers written in plain decimal.

This is what `serde_json::Value::to_string` produces, and another implementation must produce the same bytes.

From `strictBlockHeight` on, a block contains only the fields the block hash covers (plus, inside `txler`, transaction
bodies, which their signatures cover). The measured bytes are therefore all hashed or signed content: a copy inflated with
extra fields is rejected by the strict form before its size matters.

## Timestamp games and the node clock

No consensus rule changes here; this records what the time rules allow (measured by `tests/time_games.rs`, a model of 3000
blocks with a fixed hash rate; work relative to the equilibrium).

| Game | Untimed rule | Timed, before `timeHeight` (2 h ahead) | Timed, from `timeHeight` (3 min ahead) |
|---|---|---|---|
| Push time ahead (any share of blocks) | impossible (no time field) | work falls once to 0.050, overshoots to at most 2.25, back to 1.00; chain clock up to 2 h ahead; the 2 h gained once | work dips once to 0.853, at most 1.015, back to 1.00; chain clock at most 3 min ahead; the 3 min gained once |
| Parent + 1 ms (share p) | impossible | p <= 0.5: work at most 1.053; p = 0.75: 1.186; p = 0.9: 2.091 then a dip to 0.881; never faster than the target | same as before `timeHeight` |
| Every miner at parent + 1 ms | impossible | work grows without bound, the chain stalls until one honest block | same |

The difficulty window is a sliding 20 blocks and its span is newest minus oldest, clamped to 1/4..4 times 20 min, so a
timestamp can only shift the span by the future limit; "later than the parent" keeps time from going back.

**Node clock.** A node corrects its clock by the median of its peers' offsets (`GET /time`), at most ±10 min
(`--clock-max-correction <seconds>`, a node setting). If the median is beyond the cap, the node applies the capped value,
stops producing blocks (own mining and the miner endpoint), and warns in the log and in `/status` under `clockWarning`
(`needed`, `cap`, `applied`, `producing`) until a measurement is within the cap again. The key is absent while the clock is fine.

**Program version.** The answer to `GET /time` also has `version`, the release number (for example `0.1.0`), and `/status` has `version`
and `peerVersionClaims` (peer URL -> what it said, or null if that is not three numbers with dots). They are for operators. The commit
and the kind of build are not sent. A peer's version is a claim that
nobody checks; no rule, no rules hash and no choice of peers depends on it (`src/version.rs`).

## Parameters

Tunable consensus values come from the rules file. Each value has a default, which is what applies when the file sets nothing. A schedule changes values from a height on:

```json
"params": [{ "height": 120000, "values": { "blockMaxTxs": 2000 } }]
```

- A value applies to blocks at heights at or above its entry. Earlier blocks are always checked with the value of their own height.
- An entry that does not name a parameter keeps the earlier value.
- Each entry is exactly `{ "height": <integer >= 0>, "values": { <at least one name> } }`. Two entries at the same height are not allowed, because which one wins would depend on file order.
- A rules file with a malformed entry, a duplicate height, an unknown name, a non-integer, or a value outside the allowed range is refused at start (`rules invalid`). The node does not run with it.
- Values are always integers. Ratios are in basis points (1/100 of a percent).

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `blockMaxTxs` | 1000 | txs per block | 1 to 100000 | `blockLimitHeight` | 5x the largest block seen on the private chain (200 txs), small enough that a block verifies in well under a second. |
| `blockMaxBytes` | 1000000 | bytes of compact block JSON | 10000 to 100000000 | `blockLimitHeight` | 12x the largest block seen (78603 bytes), and the size a slow link still relays within one block interval. |
| `nameCommitMinAge` | 3 | blocks | 1 to 10000 | `nameCommitHeight` | A reveal needs its commitment this deep, so a name seen in the queue cannot be answered with a fresh commitment in the next blocks. |
| `nameCommitMaxAge` | 1440 | blocks | 2 to 1000000 | `nameCommitHeight` | About one day: an unrevealed commitment's deposit burns after this, so keeping a standing ambush costs a deposit per day. |
| `nameDepositBps` | 1000 | basis points of the name price | 0 to 10000 | `nameCommitHeight` | 10%: a day of ambush costs a tenth of the price (about 36 times the price per year); more would reveal the price class, less would make ambushes cheap. |
| `nameCommitsPerSender` | 20 | open commitments | 1 to 1000 | `nameCommitHeight` | Bounds cheap commitment piling by one sender. |
| `nameGraceBlocks` | 10080 | blocks | 0 to 1000000 | `nameCommitHeight` (names expiring at or after it) | About a week after expiry in which the name still resolves and only its owner can renew it. |

| `proberNodesMax` | 5000 | nodes in the list of one prober | 1 to 20000 | `proberRecordHeight` | Far above what the payout list of a block has room for; it bounds the state, and with it the size of a record (2 bytes per node and 2000 more). |
| `proberNodeIdle` | 10080 | blocks | 1 to 1000000 | `proberRecordHeight` | About a week without a result of a prober, after which that prober's scores for the node are deleted. In normal operation this is the limit that decides: a week is 672 rounds at 900 s, 2016 at 300 s. |
| `proberNodeIdleRounds` | 50 | records of the prober | 2 to 100000 | `proberRecordHeight` | The time must have passed in the prober's own work too. It decides after a silence: a prober that returns after weeks needs 50 records (12.5 hours at 900 s, 4 at 300 s) before anything goes. More than the 45 records that a first round with a full list of new nodes can take. Not 1, or the first record after a silence would delete. |

The schedule must keep every `nameGraceBlocks` above every `nameCommitMaxAge` (the default and every entry). Whether a name was free at a commitment's height is answered from the current record alone (its registration height and the end of the previous ownership). That is correct only if a reveal window can never contain a whole earlier ownership. For example, raising `nameCommitMaxAge` to 1,000,000 from some height X while an older ownership ended with the old grace of 10,081 blocks would allow that: a registration lasts at least 525,600 + grace blocks, which is less than a 1,000,000-block window, so the answer could be wrong. Such a schedule is refused at start.

Finality v2 (rules key `finalityV2Height`; see CONSENSUS-FIXES section 4 for the reasons). When the key is set, the rules are
refused unless the start checkpoint is given as below, `strictBlockHeight` is set at or below `finalityV2Height`, `finalityEpochBlocks` > `stateDepth`, `finalityInactivityBlocks` >= `finalityEpochBlocks`,
`finalitySpanEpochs` >= 2 at every height, and `finalityEpochBlocks` and `finalitySpanEpochs` do not change after
`finalityV2Height` - 1.

**Start checkpoint S.** With H = `finalityV2Height` > 1 the rules need `finalityV2Start`: `{ "height": S, "hash": <64 lower-case hex> }` with
1 <= S < H, exactly these two fields. From H on a block whose chain does not contain that block is invalid (`v2-start`); below H such a
chain is valid but a node with these rules never takes it as its tip. With H = 1 the key must be absent: S is the network's root, height
0 (source hash `0` in a vote on the unnamed network). S is justified and final without votes; the blocks between S and H become final
only under a voted final. A vote's target must be at or above H (`oy-target`); its source is S or a justified block at or above H.

A node warns in its log and in `/status` `finalityV2.startWarning` (from the moment S is loaded) when the state of S has fewer than
`finalityMinMembers` members, with the number, and always when H is 1.

**Epochs** count from H. The member set of an epoch comes from the state of its snapshot block:

| Epoch | Heights | Snapshot |
|---|---|---|
| 0 | H to H + E - 1 | S |
| 1 | H + E to H + 2E - 1 | S |
| e >= 2 | H + eE to H + (e + 1)E - 1 | H + (e - 1)E |

**Who goes first when the change limit applies.** At most delta identities join and at most delta leave per epoch (from epoch 2 on; epochs 0
and 1 take every candidate at S). The order at a snapshot is by rank, the lowest first:

`rank = sha256(snapshot block hash || address)`

over 152 ASCII bytes: the 64 lower-case hex characters of the hash, then the 88 lower-case hex characters of the address. Ranks compare as
32-byte big-endian numbers. Once bonds are required, joiners go by the height of their bond first (the block of `uye-ol`) and by rank among
bonds of one block; leavers always go by rank alone. Whoever still waits is ranked anew at the next snapshot. Only the miner of the
snapshot block can influence ranks, by discarding blocks it has found, at a full proof of work each. The rules
require `strictBlockHeight` at or below `finalityV2Height` because without the strict form one RandomX proof of work has more than one
block hash (the nonce spelled `5` or `5.0`).

Inactivity applies at a snapshot once its window of L blocks lies at or after H, and the RECOVERY distance of a final whose previous final
is S counts from H.

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `finalityEpochBlocks` | 720 | blocks | 2 to 1000000 | `finalityV2Height` | E: about 12 hours; member sets change per epoch; also the RECOVERY threshold and the depth limit without finality. |
| `finalityCheckpointEvery` | 1 | blocks | 1 only | `finalityV2Height` | C: votes target every C-th height from H on, and finality needs a link to the next such height. Only 1 (every block) is accepted: other values are not validated. |
| `finalityInactivityBlocks` | 1440 | blocks | 2 to 1000000 | `finalityV2Height` | L = 2E: a member silent for two epochs leaves at the next snapshot. |
| `finalitySpanEpochs` | 3 | epochs | 1 to 1000 (at least 2 with the key) | `finalityV2Height` | K: a normal link spans up to two epochs; after a permanent loss finality returns within about K epochs. |
| `finalityChangeBps` | 2500 | basis points of the set size | 0 to 10000 | `finalityV2Height` | delta = max(min, n/4): at most delta members join AND at most delta leave per epoch (up to 2 delta changes). |
| `finalityChangeMin` | 1 | members | 0 to 1000 | `finalityV2Height` | delta is at least one, so small sets can still change. |
| `finalityMinMembers` | 3 | members | 1 to 1000 | `finalityV2Height` | A smaller set counts as empty (no supermajority). |
| `finalityActivityPerBlock` | 16 | records per block | 0 to 1000 | `finalityV2Height` | Activity votes of candidates per block: about 7.5 KB, far more slots than candidates need. |

**Conflicting finals** (`finality::resolve_conflicts`; node behaviour, not a block validity rule). **A node never revisits a final older than W;
conflicts within W are judged by the halt rule.** W = 2E, the time evidence has to reach a bond. A final is older than W when the block that
decided it lies more than W blocks below the node's tip, or is older than W block times by the node's clock. A branch that forks below such a
final is refused (`settled`), block by block and as a whole, with a warning and without a halt. Within W a node that has verified two branches with
conflicting finals judges each by its lowest final above the fork, and by nothing after it:

| ours | the other | the node |
|---|---|---|
| normal | RECOVERY | ignores the other branch, warns, goes on |
| normal | normal | halts: more than 1/3 of a common member set signed conflicting votes |
| RECOVERY | RECOVERY | halts |
| RECOVERY | normal | halts; an operator decides |

An ignored branch is remembered by the block that decided its lowest final above the fork (at most 1000, in memory). Blocks on it are
refused with `ignored-branch` before any validation and are neither passed on nor served, and a peer from which the node fetched one is
removed until a restart. Evidence (at most one per voter) from both branches' blocks is submitted in every case that is judged. A refused branch is
not read, so its blocks give no evidence; votes the node saw before, or gets by `POST /vote`, still do.

Within W the judgement does not depend on when a node looks. At W it does: clocks, tips and the moment a node sees the branch differ, so of two
honest nodes one can halt (`finalityV2.halted`, CONFLICTING FINALITY in the log) and the other refuse the branch (a warning, `finalityV2.unverifiedFinals`).
The price of the limit: two sides that both finalized through RECOVERY and meet later than W stay split, with a warning. `--finality-checkpoint` is the
way around the limit. A halt is stored in `finality-halt.json` and stays in force over restarts until the checkpoint is on the node's chain, above the fork.

**Deep resync** (`src/resync.rs`; only with finality v2). Started by a peer's claimed final that this node cannot verify, or by a `--finality-checkpoint`
that is not stored. Only over Noise; peers of `--peers` first, then chosen, then announced ones. `GET /blocks/<hash>` gives a run of blocks from that one
downward, highest first: at most 500 blocks and about 4 MB, at least one; it ends above a block that the serving node cannot read back from its disk. Limits per attempt: 20,000 blocks, 256 MB, 2 hours (ten times that for a checkpoint).
After an attempt without a result the identity is asked again after 10 minutes, doubled each time, at most a day. Order: links and heights, then form, time,
required work and proof of work of all blocks, then the state at the fork (the node's own stored blocks replayed) and full validation, then the claim. Refused if
the fork, or the node's own highest final, is older than W, unless a checkpoint orders it.

Bonded membership (rules key `bondHeight`; see "Bonded membership" above). When the key is set, the rules are refused unless
`finalityV2Height` <= `bondHeight` and, from `bondHeight` on, `bondUnbondBlocks` >= 4 x `finalityEpochBlocks` and
`bondGraceEpochs` <= `bondGraceMax` at every height.

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `bondAmount` | 1000000000 | units (10 JJ) | 1 to 100000000000000 | `bondHeight` | A test-network amount: enough to lose, small enough for every tester. The private chain sets no `bondHeight`. A bond keeps the amount it was locked with when the parameter changes. |
| `bondUnbondBlocks` | 2880 | blocks | 8 to 100000000 (at least 4E with the key) | `bondHeight` | 4E: membership lasts up to 2E - 2 blocks after `uye-cik`, then W = 2E remains for evidence. Fixed for a bond when its unbonding starts. |
| `bondSlashBps` | 5000 | basis points of the bond | 1 to 10000 | `bondHeight` | Half: a double vote by mistake (a restored backup) hurts but does not ruin, and it still deters. |
| `bondSlashRewardBps` | 500 | basis points of the slashed part | 0 to 5000 | `bondHeight` | 5%: a reason to include evidence. At most half, so a member that mines the evidence against itself still loses. |
| `bondGraceEpochs` | 2 | epochs | 0 to 1000 | `bondHeight` | Time to bond before the bond is required. |
| `bondGraceMax` | 8 | epochs | 0 to 1000 | `bondHeight` | A hard end: with too few bonds finality stops instead of resting on scores for ever. |

Limits of the free-tx queue are node options, not consensus parameters: each node chooses them for its own queue.

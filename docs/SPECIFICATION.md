# JJ specification

What a second implementation needs to check a JJ chain and to follow the same one. It describes what the code in `src/` does, also where that is odd:
blocks made under an old rule stay valid under it, so a historic mistake is a rule now.

| Part | What it is | Deviating means |
|---|---|---|
| **A. Consensus rules** (sections 1 to 12) | when a block is valid, and the state after it | another chain |
| **B. Which chain a node follows** (sections 13 to 15) | choice between valid blocks, the clock, halts. Two correct nodes can differ for a while | following another branch, or none |
| **C. Network** (section 16) | how blocks and transactions travel | no contact |

Names and their English meaning: [`PROTOCOL.md`](../PROTOCOL.md). Reasons for default values, what a node keeps and passes on, mail, sites and the
encrypted transport are there too. Test vectors: [`tests/vectors/spec`](../tests/vectors/spec), one file per subject, named in each section (**Vectors:**).
A test makes them again with the real code (`tests/spec_vectors.rs`).

The word "invalid" with a name in parentheses, for example (`tx-seq`), gives the name the reference implementation reports. The names are no rule. Only
valid or invalid is. Where a block breaks several rules, the order of the checks decides the name, nothing else.

## Contents

- A: [1 Terms](#1-terms) · [2 Data](#2-data) · [3 Blocks](#3-blocks) · [4 Proof of work, time, difficulty](#4-proof-of-work-time-difficulty) ·
  [5 Transactions](#5-transactions) · [6 Order of events in a block](#6-order-of-events-in-a-block) · [7 Probers and scores](#7-probers-and-scores) ·
  [8 Rewards](#8-rewards) · [9 Rules file and heights](#9-rules-file-and-heights) · [10 Finality v2: records, sets, finals](#10-finality-v2-records-sets-finals) ·
  [11 Bonds](#11-bonds) · [12 Parameters](#12-parameters)
- B: [13 Fork choice](#13-fork-choice) · [14 Conflicting finals](#14-conflicting-finals) · [15 Finality v1](#15-finality-v1)
- C: [16 Exchange](#16-exchange)
- [17 Not specified](#17-not-specified)

---

# Part A. Consensus rules

## 1. Terms

| Term | Meaning |
|---|---|
| unit | the smallest amount. 1 JJ = 100,000,000 units. All amounts in blocks and in the state are integers in units |
| height | number of a block: parent + 1. The first block has height 1; the root has height 0 and is no block |
| parent, ancestor | `onceki` names the parent. "Ancestor" includes the block itself only where that is said |
| state | everything that follows from a chain up to a block: balances, sequence numbers, names, commitments, scores, lists, bonds, finality data, supply |
| state before / after | the state of the parent / of the block itself |
| node, identity | an address (2.6) under which a node works and votes |
| prober | an address that the rules allow to write test results |
| effective score | the score of a node for one work kind that all rules read (7.2) |
| tip | the block whose chain a node follows |
| **Finality v2** | |
| H | `finalityV2Height` |
| S | the start checkpoint (10.2). Not to be confused with S in a signature |
| checkpoint | a block, named by height and hash. Every block from H on is one |
| link s -> t | a vote's content: source checkpoint s, target checkpoint t |
| justified, final | 10.5 |
| RECOVERY, normal | the two marks of a final (10.6) |
| E, L, K | `finalityEpochBlocks`, `finalityInactivityBlocks`, `finalitySpanEpochs` |
| epoch, snapshot | E blocks with one member set; the block from whose state the set is computed (10.3) |
| member | an identity in the set of an epoch |
| candidate | an identity that a set could take in (10.3) |
| delta | how many identities may join, and how many may leave, per epoch (10.3) |
| W | 2E: how long evidence has to reach a bond, and how old a final can be before a node no longer reconsiders it |

`floor` rounds down. `||` joins byte strings. "From height X on" includes X.

## 2. Data

### 2.1 Integers

An *integer field* holds a whole number with an absolute value of at most 2^53 - 1 (9,007,199,254,740,991). The state uses signed 64-bit integers; no valid
chain reaches their limits.

A **plain integer** is a JSON number written as digits with at most a minus sign before them: no point, no exponent, not `-0`, and in the range above. (JSON itself has neither leading zeros nor a plus sign.) **Writers write
plain integers only.**

- **From `strictBlockHeight` on** a block is invalid if any number in it, at any depth and in its transactions too, is no plain integer (3.5).
- **Below that height** the value counts, not the spelling: `5`, `5.0` and `5e0` are all 5 in an integer field, and a number above 2^53 - 1 is in none. But the spelling is part of what is hashed and signed, in the
  compact form of 2.2: `5` stays `5`, `5.0` and `5e0` become `5.0`. No known program has ever written such a number; a chain could still hold one.

### 2.2 JSON and its compact form

Blocks and transactions are JSON (RFC 8259) in UTF-8. Hashes, signatures and sizes never use the bytes as they arrived. They use the **compact form**: the text is
read and written again:

- no white space outside strings;
- the keys of an object in the order in which they arrived. If a key occurs twice, the last value counts and stands at the place of the first;
- a number that arrived without fraction and exponent, is not `-0` and lies between -2^63 and 2^64 - 1: the same digits;
- every other number is a double: the nearest one to the decimal value, ties to even. A number too large for a double is refused. It is written with the fewest digits that give the same double back (of several, the nearest to it), always with
  a point or an exponent: for absolute values from 1e-5 up to below 1e16, and for zero, as a decimal fraction with at least one digit behind the point (`1000.0`, `0.00001`, `-0.0`), otherwise as `d.ddde+16` or `de-7`, with the sign of
  the exponent always there. Reading it again gives the same double and the same text;
- in strings `"` as `\"`, `\` as `\\`, U+0008 `\b`, U+0009 `\t`, U+000A `\n`, U+000C `\f`, U+000D `\r`, every other character below U+0020 as `\u00` and two lower-case hexadecimal digits.
  Everything else as UTF-8 itself: `/`, U+007F, U+2028 and non-ASCII characters are not escaped.

A text that is no JSON, has anything after the value, contains half of a surrogate pair, or has more than 127 arrays and objects inside each other (the outermost one counts) is refused, and so is a text that is not UTF-8 or begins with a byte order mark.

So two texts that differ only in white space or escapes are the same block or transaction; two that differ in key order are not. **Vectors:** `json.json`.

### 2.3 What a signature covers

The signature of a transaction covers the UTF-8 bytes of the compact form of the transaction object **without the key `imza`**, the other keys in their order. The place of
`imza` in the object is free, except in `denemeler` (7.4). **Vectors:** `transactions.json`.

### 2.4 Hashes

`sha256` is SHA-256 over the bytes of a text, written as 64 lower-case hexadecimal characters unless "32 bytes" is said.

### 2.5 Signatures

ed25519 (RFC 8032, without context or prehash). Address and signature are accepted only in the forms of 2.6. With public key A, signature (R, S), message M, group order
L = 2^252 + 27742317777372353535851937790883648493 and base point B, a signature is valid when all of these hold:

1. A is canonical: its y coordinate, read without the highest bit, is below 2^255 - 19. A and R decode to points of the curve.
2. S is below L.
3. Neither A nor R has small order (order 1, 2, 4 or 8).
4. With k = SHA-512(R || A || M) as a little-endian number mod L, the point S·B - k·A, **encoded, has exactly the 32 bytes of R**. This is the equation without
   cofactor, and it excludes every non-canonical spelling of R.

A key with a torsion part that is not of small order is not refused by itself; rule 4 decides. Batch verification with cofactor accepts signatures that this rule refuses and must not be used.
The same rule holds for transactions, votes and evidence. **Vectors:** `signatures.json`, and `tests/vectors/wycheproof_ed25519_test.json` for the general part.

### 2.6 Addresses

An address is 88 lower-case hexadecimal characters: the DER form of an ed25519 public key, that is the fixed prefix `302a300506032b6570032100` and the 32 bytes of the key.

- As a **signer** an address must have this form with this prefix, and the key must pass 2.5.
- As a **recipient** (`al`, `odul`, `dugum`) only "88 characters, 0-9 and a-f" is checked. JJ sent to something that is no key is lost.
- The miner (`kazan`) is not checked at all: any string is valid and gets the reward as a balance under that string.

The form `jj1...` is for display and input in wallets. It never occurs in blocks.

### 2.7 Doubles

Scores, shares and the required work are computed with IEEE 754 doubles (binary64), rounding to nearest, ties to even, **in the order of operations that is written here**.
No fused multiply-add and no wider intermediate results. Decimal constants such as 0.9 are the nearest doubles.

## 3. Blocks

### 3.1 Root

The root is the `onceki` of the first block. On a network without a name it is the text `0`, on a named one `sha256("JJ ag " || name)`. The state of the root is empty
(supply 0). A block of one network can so never belong to the chain of another. **Vectors:** `block-hash.json`.

### 3.2 Fields

| Field | Type | Content |
|---|---|---|
| `yukseklik` | integer | height: parent + 1 |
| `onceki` | string | the `hash` of the parent, or the root |
| `kazan` | string | who gets the rest of the reward and the fees |
| `zorluk` | integer | leading zero bits of the hash, in blocks without time (4.1). From `timedHeight` on it has no meaning and is not checked; the program writes the network's difficulty |
| `txler` | array | the transactions, in order |
| `odeme` | object | payouts: address -> units (8) |
| `nonce` | integer | free; with RandomX 0 to 2^32 - 1 |
| `oylar` | array | finality records (10.1); absent if there are none; only from H on |
| `zaman` | integer | time of the block, UNIX time in milliseconds; from `timedHeight` on |
| `is` | integer | required work (4.4); from `timedHeight` on |
| `hash` | string | 3.3 |

The order of the keys in a block is free. It changes the block's text but neither its hash nor its size. The program writes them in the order of this table.

### 3.3 Hash

`hash = sha256(T)`, where T is the compact form of an object with these keys in this order:

| Key | Value |
|---|---|
| `y` | `yukseklik` |
| `o` | `onceki` |
| `k` | `kazan` |
| `n` | `nonce` |
| `z` | `zorluk` |
| `t` | array of the `imza` values of the transactions, in block order (`null` for a transaction without one). The transactions themselves are not hashed: their signatures cover them |
| `d` | `odeme`, its keys in the order of the block |
| `s` | `zaman` |
| `i` | `is` |
| `v` | `oylar`, the whole array, only in a block at or above H |

A field that the block does not have is left out, with its key. `t` is always there: `[]` if `txler` is missing or no array, and `null` in it for an entry that is no object or has no `imza`. A field with the
value `null` is there and is hashed as `null`. Below H, and on a network without H, `oylar` is not in the hash.
**Vectors:** `block-hash.json` (with the hashed texts).

### 3.4 Size

The size of a block is the number of bytes of its compact form **with `hash`** and without a line feed. From `blockLimitHeight` on a block has at most `blockMaxTxs`
transactions and at most `blockMaxBytes` bytes (12), with the values of its own height (`too-large`).

### 3.5 Strict form

From `strictBlockHeight` on a block is valid only if (`format`)

- it has no other fields than those of 3.2, `zaman` and `is` only from `timedHeight` on, `oylar` only from H on;
- `zorluk` is an integer, `nonce` an integer of at least 0, `kazan` a string, `txler` an array, `odeme` an object, and `oylar`, if there, an array;
- every number anywhere in the block, also inside the transactions and in fields that no rule reads, is a plain integer (2.1).

Below that height:

- additional fields are ignored and not hashed;
- `kazan` can be anything. The balance that gets the reward is named by a text: a string is itself, a missing field `undefined`, `null` is `null`, everything else its compact form. That is only the name of the balance: the hashed text has `kazan` as it is in
  the block, and no `k` if it is missing;
- a missing `txler`, or one that is no array, counts as empty. An entry of it that is no object makes the block invalid (`tx-sig`);
- `nonce` can be anything while the proof of work is SHA-256 (4.1), because only the hash covers it. With RandomX it must be an integer from 0 to 2^32 - 1 (`rules`);
- `zaman` or `is` with the value `null` is there, so below `timedHeight` it makes the block invalid (`rules`).

### 3.6 Validity

A block is checked in this order. The state before is the state of the parent, which must be valid itself.

| | Check | Error |
|---|---|---|
| 1 | `hash` is a string and equal to 3.3 | `hash` |
| 2 | `yukseklik` is an integer | `height` |
| 3 | count and size (3.4) | `too-large` |
| 4 | strict form (3.5) | `format` |
| 5 | with H set: no `oylar` below H. At or above H, if there is an `oylar`, its form (10.1). Without H the field is ignored | `oylar-height`, `oylar-format` |
| 6 | below `timedHeight`: neither `zaman` nor `is`; proof of work 4.1 | `rules`, `bad-pow` |
| 7 | `onceki` is the root or a known valid block | `unknown-parent` |
| 8 | height is the parent's + 1 | `height` |
| 9 | from `timedHeight` on: `zaman` and `is` are integers (`rules`); time (4.2: `time-behind`, then `time-ahead`); `is` is the required work of 4.4 (`bad-pow`); with RandomX the range of `nonce` (`rules`); proof of work 4.1 or 4.3 (`bad-pow`) | as named |
| 10 | every transaction, in order (5 and 6) | `tx-` and the name of section 5 or 7; `unauthorized` becomes `tx-auth` |
| 11 | `odeme` (8) | `payouts` |
| 12 | from H on: S is on the block's chain; then the finality records (10) | `v2-start`; `oy-...`, `kanit-...` |

**Vectors:** the `chain-*.json` files. Each has the rules, the difficulty, blocks in the order in which they are given to a node, the result of each, and the state after each valid one.

## 4. Proof of work, time, difficulty

### 4.1 SHA-256

**Below `timedHeight`** (always, without that key): `zorluk` is at least the network's difficulty D, and the hash begins with at least `zorluk` zero bits. Work of the block:
2^`zorluk`. D is the rules key `difficulty`. If a rules file does not have it, D is an option of the program (`--difficulty`, 16 if that is not given either); **then the rules hash does not cover it**, and every node of the network has to be given
the same value. If `zorluk` is not a whole number (possible only below `strictBlockHeight`), the number of zero bits is compared with it rounded down, and the work is still 2^`zorluk`, computed as a double.

**From `timedHeight` on, below `randomxHeight`**: the hash, read as a 256-bit big-endian number, times `is` is below 2^256. Work of the block: `is`.

### 4.2 Time

From `timedHeight` on:

- `zaman` is greater than the parent's `zaman`. The first block with a time, whose parent has none, has no lower limit.
- `zaman` is at most the node's network clock plus 7,200,000 ms; from `timeHeight` on plus `futureLimit` ms (180,000 if the key is absent).

The second rule depends on the moment. A block that is refused for it can be valid later, so it must not be remembered as invalid. It is not applied to a past chain.

### 4.3 RandomX

From `randomxHeight` on, if `timedHeight` is reached too. The algorithm is RandomX with the standard parameters: <https://github.com/tevador/RandomX>, commit
`6fe0e390acc28a50bfe7f59603c2a6effae4a7cd`, its `doc/specs.md`. `third_party/RandomX` is that commit (one file has other line ends); `scripts/check-randomx.sh` compares them. `randomxVersion` 2 selects the
second version of the algorithm (`doc/design_v2.md` and the flag `RANDOMX_FLAG_V2` of the same commit); 1 and an absent key mean version 1.

**Input**, 76 bytes:

| Bytes | Content |
|---|---|
| 0 to 3 | `JJRX` |
| 4 | 1, or 2 with `randomxVersion` 2 |
| 5, 6 | 0 |
| 7 to 38 | SHA-256 (32 bytes) of the text T of 3.3 **without the key `n`** |
| 39 to 42 | `nonce`, 4 bytes, little-endian |
| 43 to 75 | 0 |

**Key**, 32 bytes. With P = `randomxEpoch` (2048 if absent) and G = `randomxLag` (64 if absent), the seed height for a block at height h is

- 0 if h <= P + G,
- otherwise floor((h - G - 1) / P) * P.

Seed height 0: the key is SHA-256 of the text `JJ RandomX tohum 0`. Otherwise it is the 32 bytes of the hash of the block at the seed height **on the same chain**. Heights
count from 0, not from `randomxHeight`, so the first RandomX block of a network that changes over late already uses a block hash as its key.

**Result.** In version 1 the proof of work value is the RandomX hash. In version 2 it is BLAKE2b with 32 bytes of output over the 76 bytes of input followed by the RandomX hash.

**Comparison.** The value, read as a 256-bit **little-endian** number, times `is` is below 2^256. The `hash` of the block (3.3) is computed as always and has to meet nothing.
Work of the block: `is`. **Vectors:** `randomx.json`, `chain-randomx-v1.json`, `chain-randomx-v2.json`.

### 4.4 Required work

`is` must be equal to the value computed here from the parent p. Let T = `blockTime` in ms (60,000), N = `window` (20).

1. Go back from p and take blocks as long as they have a time (from `timedHeight` on), at most N + 1 blocks. If the new block is a RandomX block, take only blocks at or above `randomxHeight`.
2. With fewer than 4 blocks: `is` = `initialWork`, or 2^D if that key is absent; for a RandomX block `randomxInitialWork` (1000).
3. Otherwise let n = number of blocks - 1 and, in doubles,
   - span = max(n * T / 4, min(n * T * 4, time of the newest - time of the oldest)), the products from left to right;
   - total = sum of `is` of the n **newest** blocks, from the newest on (the oldest is not counted);
   - `is` = max(16, floor(total * T / span + 0.5)).

The minimum of 16 does not apply to step 2. **Vectors:** `difficulty.json`.

## 5. Transactions

### 5.1 Kinds and fields

A transaction is a JSON object. `tur` is its kind, `gon` the sender (2.6), `sira` the sequence number, `imza` the signature.

| `tur` | Other fields | From | Fee `ucret` | Effect |
|---|---|---|---|---|
| `para` | `al` recipient, `miktar` amount, `ucret` | always | yes | payment |
| `isim` | `isim` name; from `nameCommitHeight` on also `tuz` salt | always | none | registers or renews a name; the price is burned |
| `isim-niyet` | `ozet` commitment hash, `depozito` deposit, `ucret` | `nameCommitHeight` | yes | commitment to a name |
| `devir` | `isim` name, `al` new owner, `ucret` | `transferHeight` | yes | gives a name away |
| `bag` | `odul` address, `damga` stamp | always | none | the sender's shares of rewards go to `odul` |
| `deneme` | `dugum` node, `is` work kind, `basari` true or false | always, below `proberRecordHeight` | none | one test result |
| `denemeler` | 7.4 | `proberRecordHeight` | none | the test results of one round |
| `uye-ol`, `uye-cik` | `ucret` | `bondHeight` | yes | bond, unbond (11) |
| `takas-kilit` | `al` recipient, `miktar` amount, `ozet` hash, `son` end height, `vakit` end time, `ucret` | `swapHeight` | yes | locks coins for a swap (5.6) |
| `takas-al` | `kilit` id of the lock, `acar` secret (or absent), `ucret` | `swapHeight` | yes, out of the lock | takes the coins, or gives them back (5.6) |

`ag` is the network's name (5.2).

### 5.2 Checks that all kinds share

In this order, with h the height of the block. `denemeler` has checks of its own (7.4).

1. It is an object (`sig`). From `proberRecordHeight` on `deneme` is invalid (`kind`).
2. From `feeHeight` on: the kind is one of 5.1 that exists at h (`kind`). It has no other fields than `tur`, `gon`, `sira`, `imza`, those of 5.1 and, on a named network, `ag` (`format`). Its
   compact form with `imza` has at most 700 UTF-16 code units (`format`).
3. Network (`network`). On a named network `ag`, if there, is exactly the name, and from `networkSigHeight` on it must be there. On a network without a name there must be no `ag`.
   (With rule 2 in force that case is reported as `format`.)
4. The signature (2.3, 2.5) with the key of `gon` (`sig`).
5. `sira` is a number equal to the sender's sequence number in the state (`seq`). It begins at 0, counts all kinds together, and grows by 1 with every valid transaction.
6. The checks of the kind (below).

**minFee** is the rules key `minFee` (100,000 units if absent). It is not scheduled: one value for all heights.

### 5.3 Payments and reward addresses

**`para`.** `miktar` is an integer above 0, `ucret` one of at least 0 (`amount`). From `feeHeight` on: `al` is an address (`recipient`), `ucret` >= minFee (`fee`). The balance is at least
`miktar` + `ucret` (`balance`). Sender - (`miktar` + `ucret`), then recipient + `miktar`. A payment to oneself is valid.

**`bag`.** `odul` is an address (`reward`). From `feeHeight` on: `damga` is an integer of at least 0, and `sha256` of the signed text (2.3) begins with at least 20 zero bits (`stamp`). A later `bag` replaces
the earlier one; there is none that removes it. Anybody can send it, not only nodes.

### 5.4 Names

A name has 1 to 32 characters `a` to `z`, `0` to `9` and `-`, and begins and ends with a letter or digit (`name-format`).

| Length | 1 | 2 | 3 | 4 | 5 and more |
|---|---|---|---|---|---|
| Price in JJ | 500 | 100 | 20 | 5 | 1 |

The state keeps for a name: owner, `expiry` (the last height at which it is registered), `reg` (height at which the present ownership began) and `prevEnd` (last height of the ownership
before). A registration lasts Y = 525,600 blocks. The price leaves the supply.

**`isim` below `nameCommitHeight`.** A name is held while `expiry` >= h. If somebody else holds it: `name-taken`. The balance must cover the price (`balance`). Held by the sender: `expiry` + Y, otherwise
`expiry` = h + Y and the sender is the owner. `reg` and `prevEnd` are set to -1 in both cases.

**`devir`** (the same at all heights). `isim` is a name and `al` an address (`format`); `ucret` >= minFee, also below `feeHeight` (`fee`); the sender is the owner and `expiry` >= h (`name-owner`); the balance covers the fee (`balance`).
The owner changes; `expiry`, `reg` and `prevEnd` stay. **A name in its grace cannot be transferred.**

#### Names with commitments, from `nameCommitHeight` on

All parameters below are read at the height h of the block with the transaction.

**End of an ownership.** End(name) = `expiry`, plus `nameGraceBlocks` if `expiry` >= `nameCommitHeight`. A name is *taken* at h if h <= End. (In the grace it still resolves and only its owner can renew it.)

**`isim-niyet`.** `ozet` is 64 lower-case hexadecimal characters (`format`). It should be `sha256("JJ isim|" || name || "|" || salt || "|" || address of the sender)`; the chain cannot check that.
`depozito` is an integer of at least 0 (`amount`); `ucret` >= minFee (`fee`); the state has no commitment with this sender and `ozet`, used or not (`commit-exists`); the sender has fewer than
`nameCommitsPerSender` unused commitments of height >= h - `nameCommitMaxAge` (`too-many-commits`); the balance covers `ucret` + `depozito` (`balance`). Both are taken from the balance. The deposit stays part of the supply.

**`isim`.**

1. If the name is taken by the sender and there is no `tuz`: a plain renewal. The balance covers the price (`balance`), `expiry` + Y, `reg` and `prevEnd` stay.
2. Otherwise `tuz` is required (`name-commit` if absent). It is 32 lower-case hexadecimal characters (`format`). The state has an unused commitment of the sender for this name and salt, made at height c, and
   `nameCommitMinAge` <= h - c <= `nameCommitMaxAge` (`name-commit`). Let P be the price, D the deposit, M = floor((P * `nameDepositBps` + 9999) / 10000) the least deposit.

| The name at h | Result (valid in every line unless an error is named) |
|---|---|
| taken by somebody else | nothing is registered. If `prevEnd` < c < `reg` (it was free at c and registered after it) and D >= M, D goes back to the sender. Otherwise D is burned |
| free, but not free at c | nothing is registered, D is burned |
| taken by the sender | D + balance >= P (`balance`). A renewal: `expiry` + Y, `reg` and `prevEnd` stay. D is not compared with M |
| free, also at c | D >= M (`deposit-low`), D + balance >= P (`balance`). Registered: owner = sender, `expiry` = h + Y, `reg` = h, `prevEnd` = End of the old record at h, or -1 if there was none |

In the last two lines the balance changes by D - P and P is burned. In every valid line the commitment is used up: its deposit is 0 and it stays in the state until it is too old.

**Free at c**: there is no record; or `prevEnd` < c < `reg`; or c > End (read at h). The record alone is enough because the rules keep every `nameGraceBlocks` above every `nameCommitMaxAge` (9.3).

**End of the block.** Commitments with h - c > `nameCommitMaxAge` are removed, and the deposits of unused ones are burned.

**Vectors:** `names.json`, `chain-names.json`, `chain-basic.json`.

### 5.5 Below `feeHeight`

These transactions are in old chains, so their rules stay. Nothing but the following is different:

- The kind is checked after signature and sequence number. Any other field may be there, and there is no limit of size.
- `para`: `ucret` may be 0, but must be there. `al` can be any JSON value or absent; the balance that gets the amount is named by a text: a string is itself, an absent field `undefined`, `null` is `null`, everything else its compact form.
- `deneme`: the node is named in the same way from `dugum`. `basari` counts as failed if it is absent, `null`, `false`, 0 or the empty string, otherwise as good.
- `bag` needs no stamp.

**Vectors for 5.1 to 5.5:** `tx-checks.json`.

### 5.6 Locked swaps

> **Not for coins of value yet.** Two people use these locks to exchange JJ for a coin of another chain, and the one who pays there relies on this chain keeping the lock. `swapHeight` belongs on a network whose coins have value only when
> 1. finality v2 is in force there, with members run by independent operators, and has been stable, and
> 2. several independent miners make blocks, so that no single one can leave out a claim.
>
> A program cannot check either, so the rules file is accepted without them. On a test network the key can be set at any time.

A **lock** has a sender, a recipient, an amount, a hash, an end height and an end time. Its **id** is the SHA-256 (2.4) of the signed text (2.3) of its `takas-kilit`, so it stands for every term, the sequence number and the network.

**`takas-kilit`**, in this order:

1. `al` is an address other than `gon` (`recipient`).
2. `miktar` is an integer of at least `swapMin` (`amount`).
3. `ozet` is 64 lower-case hexadecimal characters (`format`).
4. `ucret` >= minFee (`fee`).
5. `son` is an integer from h + `swapMinBlocks` to h + `swapMaxBlocks` (`swap-end`).
6. `vakit` is an integer from 0 to `zaman` of the parent + `swapMaxTime`, where a parent without a time counts as 0 (`swap-end`).
7. The balance is at least `miktar` + `ucret` (`balance`).

Sender - (`miktar` + `ucret`). The lock is open.

**`takas-al`**, in this order:

1. `kilit` is 64 lower-case hexadecimal characters (`format`). `acar` is absent, or a text of 0 to 256 such characters, an even number (`format`): a secret of 0 to 128 bytes.
2. There is an open lock with the id `kilit` (`no-swap`), and `gon` is its recipient (`swap-recipient`).
3. minFee <= `ucret` <= the amount of the lock (`fee`).
4. With `acar`: the SHA-256 of the **bytes** that it spells is the hash of the lock (`swap-secret`). Without: `ucret` is exactly minFee (`fee`).

The lock is gone. Its amount - `ucret` goes to the recipient with `acar`, and back to the sender of the lock without it. The balance of `gon` is not needed, so an address that never had coins can do this.

**Why the secret may have any length up to 128 bytes.** In a swap this chain is always the one where the secret is used last: the coins here are locked first, for longer, by the one who makes the secret; they show it on the other chain,
and only then the recipient needs it here. So there is one principle: **this chain must accept every secret that the other chain accepts**, unless the other chain fixes the length, or shows it, before the recipient locks anything there.
A hash does not show it. With a limit of 32 bytes here and 64 there, the maker of a 64-byte secret would take the coins there, and nobody could ever take the ones here. A program must refuse to swap with a chain that does not fit this principle; PROTOCOL.md,
"Locked swaps", has the list.

**End**, after the bonds (step 8 of section 6), with h and `zaman` of the block. A lock is first *early*, then *due*:

1. Of the early locks with end height <= h, the first `swapReturnsPerBlock` become due, in the order of end height, then id. Each gets its **return time**: the later of its end time and `zaman` of this block.
2. Of the due locks with return time <= `zaman`, the first `swapReturnsPerBlock` go, in the order of return time, then id: the amount returns to the sender, without a fee.

So a lock can still be taken in the block that ends it, and until it has gone it is open, also while it waits behind the limit. Ids are compared as text.
The return time keeps the order fair. By end time alone, new locks with an end time of 0 would go in front of all that wait, and a steady stream of them could hold the others up for ever.
`zaman` is always greater than the parent's (4.2), so a lock that becomes due in a later block has a later return time than every lock that was over before; a miner cannot change that with low times. Only locks that become due in the same block in which others are over can stand level with them, and then the id decides: at most the places of one block.

**Vectors:** `swap-checks.json`, `chain-swaps.json`.

## 6. Order of events in a block

With h the height of the block and "before" the state of its parent:

1. Scores of probers that are new at h (7.3).
2. The transactions in order, each on the state that the ones before it left.
3. Scores and lists of probers that are not allowed at h are removed (7.3).
4. The payouts, computed from the state **before** and the fees of the block (8), are compared with `odeme` and added to the balances. So nobody can spend in a block what the block pays.
   Supply + sum of the payouts - sum of the fees.
5. From `nameCommitHeight` on: old commitments go, their deposits are burned (5.4).
6. From S on: the finality records, then justified and final checkpoints, then, in a snapshot block, the set of a new epoch (10). Candidates for activity votes come from the state **before**,
   candidates for the set from the state after step 5.
7. From `bondHeight` on: every `kanit` of the block slashes its identity's bond, then the bonds whose time is over return to the balances (11).

8. From `swapHeight` on: the locks that are over return to their senders (5.6).

Supply = sum of all balances + deposits of unused commitments + bonds + open locks, after every block.

## 7. Probers and scores

Probers are the addresses that the rules allow to write results: the entry of `proberSchedule` with the largest height at or below h, or `probers` if there is none. An address that is listed twice counts once.

### 7.1 One result

A result is: prober, node, work kind (`mesaj`, `site`, `mail`, `isim`), good or failed. It moves one score p, a double: `p = p * 0.9 + x`, with x = 0.1 for good and 0.0 for failed: one multiplication, then
one addition. A score that does not exist starts at 0.5 from `scoreHeight` on and at 0.7 below it, before its first result is applied.

### 7.2 Effective score

- **Below `proberSetHeight`** there is one score per work kind and node, for all probers together. It is the effective score.
- **From `proberSetHeight` on** there is one per work kind, node and prober. The effective score of a node is the lower median over the n probers allowed at h: their values sorted, the one at index
  floor((n - 1) / 2), counted from 0, with the start value (0.5) for a prober that has none. A node for which no allowed prober has a value has no effective score.

A node counts with an effective score of at least 0.6 (the nearest double): for a share of the reward (8), and with `mesaj` as a candidate for finality (10.3, 15).

### 7.3 Probers that come and go

At the first height of `proberSetHeight`, before the transactions, every allowed prober gets the old single score of each node as its own, and the single scores are gone. If no prober is allowed at that height, the old
scores are lost. Later a prober that is allowed at h and was not at h - 1 gets, also before the transactions, the effective score of the state before for every work kind and node that has one. (This does not change any effective score at h.)

At the end of every block from `proberSetHeight` on, the scores and the list (7.4) of probers that are not allowed at h are removed. One that comes back starts with an empty list.

### 7.4 Records

**`deneme`** (below `proberRecordHeight`): the sender is allowed (`unauthorized`), `is` is a work kind (`work`), and from `feeHeight` on `dugum` is an address and `basari` a boolean (`format`).

**`denemeler`** (from `proberRecordHeight` on):

```json
{"tur":"denemeler","gon":"<prober>","liste":"<32 hex>","sonuc":"<2 hex per node>","yeni":"<90 hex per new node>","sira":17,"ag":"<network>","imza":"<128 hex>"}
```

**The list.** The state keeps a list of nodes for each prober. A node's number is its place in that list, from 0. Only the prober's own records add to its list.

| Field | Content |
|---|---|
| `gon` | address of the prober, 88 lower-case hexadecimal characters |
| `liste` | the list this record was written for, as it is before this record: the first 32 characters of `sha256("JJ dugum listesi\|" \|\| all addresses of the list in order, without separators)`. So a record signed for another list never gives a result to the wrong node, for example after a reorganization |
| `sonuc` | one byte per numbered node as two lower-case hexadecimal characters, from number 0 on. The last byte is not `00`; nodes behind it have no result. Empty if no numbered node has one |
| `yeni` | nodes that are not in the list: address and byte, 90 characters each, by ascending address, each address once. The byte is not `00`. Empty if there are none |
| `sira` | the prober's next sequence number |
| `ag` | the network's name; on a named network always there (also below `networkSigHeight`), otherwise never |

The byte of a node has two bits per work kind, from the highest: `mesaj`, `site`, `mail`, `isim`. `00` not tested, `01` failed, `10` good, `11` is invalid. Example: `mesaj` good, `site` failed, `mail`
not tested, `isim` good is binary `10 01 00 10`, hexadecimal `92`.

**There is one way to write a record.** It is invalid (`format`) unless it has exactly these fields in exactly this order with the types and forms above, at least one result, and a compact form of at most
2 * `proberNodesMax` + 2000 bytes. The limit of 700 of other transactions does not apply.

**Checks**, in this order: the form (`format`); the network's name (`network`); the sender is an allowed prober (`unauthorized`); the signature (`sig`); the sequence number (`seq`); no other record of this prober in the same
block (`probe-twice`); `liste` fits the list, `sonuc` is not longer than it, and no address of `yeni` is in it (`probe-list`); if there are new nodes, the list has at most `proberNodesMax` entries with them (`probe-full`).

**Effect.** Each result as in 7.1. Every one moves a score of its own, so their order does not matter. New nodes are appended to the list in the order of `yeni`.

**Nodes a prober has given up.** The state keeps for each prober the number of its records (the first one is 1) and the height of the first, and for each node of its list the height s and the number n of the prober's
last record with a result for it, of any kind. After the results of a record at height h with number c, a node leaves the list, and **this prober's scores for it, of all kinds, are deleted**, when both hold:

- h - s >= `proberNodeIdle`, and
- c - n >= `proberNodeIdleRounds`.

The other nodes move up and keep their order. Only the prober's own record does this, and only to its own scores.

A prober can have scores for nodes that never came into its list: from single results, or copied when it joined. They count as last tested in its first record: with its first record for which
h - first height >= `proberNodeIdle` and c - 1 >= `proberNodeIdleRounds`, all its scores for nodes that are not in its list (after the step above) are deleted. This happens once.

A node for which no prober has a score any more has no entry in the state. If it is tested again, it starts at 0.5. **Vectors:** `scores.json`, `prober-records.json`, `chain-probers.json`.

## 8. Rewards

With h the height of the block, y = floor(h / 2,102,400):

| y | 0 | 1 | 2 | 3 | 4 and more, without end |
|---|---|---|---|---|---|
| Reward in units | 500,000,000 | 250,000,000 | 125,000,000 | 62,500,000 | 50,000,000 |

Half of it is for the nodes, in four pools: `mesaj` 2000, `site` 1500, `mail` 1000, `isim` 500 parts of 10,000 of the reward, each `floor(reward * parts / 10000)`.

`odeme` is computed from the **state before**, at that state's height (effective scores, probers and start value as they apply to the parent), in doubles:

1. For each kind in the order above: take the nodes with an effective score of at least 0.6, by ascending address (byte order). sum = 0.0 plus their scores, added one by one in this order. Without a node
   the pool stays with the miner.
2. Each of them, in the same order, gets `floor((pool * score) / sum)`: the product first, then the quotient, then the floor. If that is 0, nothing is written.
3. It goes to the address that the node set with `bag` in the state before, otherwise to the node itself. Several payouts to one address are one entry with their sum.
4. `kazan` gets the reward minus all that was given, plus the fees of the block: the sum of `ucret` of its `para`, `devir`, `isim-niyet`, `uye-ol` and `uye-cik`.

`odeme` is valid if it has exactly these addresses with exactly these integers. **The order of its keys is free, but it is part of the hash.** The program writes addresses in the order of their first payout, the miner last
unless it was paid already. **Vectors:** `payouts.json`.

## 9. Rules file and heights

### 9.1 Reading it

`rules.json` is a JSON object. A key ending in `Height` switches a rule on from that height on; absent, `null` and 0 mean never. `null` counts as absent for every key. **A file with a known key whose value is not what 9.2 says (another type, `5.0` or `"5"` for an
integer, a value out of its range) is refused.** An unknown key is ignored; it still changes the rules hash, and nodes with different rules part (PROTOCOL.md, "Rules file"). Integers are plain integers (2.1), from 0 on if the table says nothing else.

`params` is a list of entries `{ "height": <integer of at least 0>, "values": { "<name>": <integer>, ... } }`: exactly these two keys, at least one value, no two entries with the same height, only names and ranges of section 12. The value of a
parameter at height h is that of the entry with the largest height <= h that names it, otherwise the default.

`proberSchedule` is a list of entries `{ "height": <integer of at least 0>, "probers": [<address>, ...] }`: exactly these two keys, no two entries with the same height. A list of probers may be empty.

### 9.2 Keys

| Key | Type, unit | If absent | Effect |
|---|---|---|---|
| `network` | string | no name; so does the empty string | root (3.1), `ag` (5.2). The program makes and asks for names of 1 to 32 characters `a-z 0-9 -` only; another text in a file is not refused |
| `networkSigHeight` | height | never | on a named network every transaction needs `ag` |
| `difficulty` | integer, 0 to 52 | an option of the program | D (4.1), and the first required work if `initialWork` is absent (4.4). It has no height, so all nodes of a network need it at once |
| `timedHeight` | height | never | `zaman`, `is`, required work instead of `zorluk` |
| `timeHeight` | height | never | the limit for times ahead of the clock is `futureLimit` instead of 2 hours. (Not `timedHeight`.) |
| `futureLimit` | integer, ms | 180,000 | see `timeHeight` |
| `blockTime` | integer from 1, **ms** | 60,000 | T in 4.4. (The option `--block-time` of a new network is in seconds.) |
| `window` | integer from 1 to 1,000,000 | 20 | N in 4.4 |
| `initialWork` | integer from 1 | 2^D | 4.4. If it is there, D has no part in the first required work; the two need not agree |
| `randomxHeight` | height | never | RandomX; works only together with `timedHeight` |
| `randomxVersion` | 1 or 2 | 1 | 4.3 |
| `randomxEpoch` | integer | 2048 | P in 4.3; 0 counts as absent |
| `randomxLag` | integer | 64 | G in 4.3 |
| `randomxInitialWork` | integer from 1 | 1000 | 4.4. Independent of D and `initialWork`: a RandomX hash costs far more than a SHA-256 |
| `feeHeight` | height | never | the strict rules for transactions: fields, size, fees, stamp |
| `minFee` | integer, units | 100,000 | least fee |
| `transferHeight` | height | never | `devir` |
| `nameCommitHeight` | height | never | commitments, deposits and grace of names |
| `scoreHeight` | height | never | scores start at 0.5 instead of 0.7 |
| `probers` | list of addresses with the prefix of 2.6; another text is refused, here and in `proberSchedule` | empty | 7 |
| `proberSchedule` | list | empty | 7 |
| `proberSetHeight` | height | never | one score per prober, median |
| `proberRecordHeight` | height | never | `denemeler` instead of `deneme` |
| `blockLimitHeight` | height | never | count and size of blocks |
| `strictBlockHeight` | height | never | strict form of blocks |
| `finalityV2Height` | height | never | H |
| `finalityV2Start` | `{ "height": S, "hash": <64 hex> }` | 10.2 | S |
| `bondHeight` | height | never | bonds |
| `swapHeight` | height | never | locked swaps (5.6; read the note there first) |
| `params` | list | empty | section 12 |
| `stateDepth` | integer, blocks | 300 | how far back a node keeps states (13.1); limits E |

An address in `probers` and `proberSchedule` has the full form of 2.6, prefix included.

Not consensus, but known keys: `finalityMin`, an integer from 0 on (section 15); `p2pEncryption`, `off`, `prefer` or `require`; `seeds`, a list of texts (both PROTOCOL.md). Other values are refused. `finalityMembers` has no effect, whatever it is.

### 9.3 Rules that do not fit together

A rules file is refused, at any height and not only at the present one, unless:

- every parameter value is in its range, and `finalityCheckpointEvery` is 1;
- with a `network` name: `timedHeight`, `strictBlockHeight` and `feeHeight` are 1. The forms without them exist only on the unnamed first chain;
- at height 0 and at the height of every entry of `params`, `nameCommitMinAge` < `nameCommitMaxAge`; and **the largest `nameCommitMaxAge` is below the smallest `nameGraceBlocks`**, where the defaults and every entry count, also those that never
  apply together. Lowering the grace below 1441 is therefore impossible;
- with H: H >= 1; `finalityV2Start` is absent if H = 1, and otherwise there with exactly its two keys, 1 <= S < H and 64 lower-case hexadecimal characters; `strictBlockHeight` <= H; every `finalityEpochBlocks` (default
  and entries) > `stateDepth`; neither `finalityEpochBlocks` nor `finalitySpanEpochs` changes in an entry at or above H compared with height H - 1; `finalitySpanEpochs` >= 2 and
  `finalityInactivityBlocks` >= `finalityEpochBlocks` at height 0 and at every entry. Without H there is no `finalityV2Start`;
- with `bondHeight`: H <= `bondHeight`; at `bondHeight` and at every later entry `bondUnbondBlocks` >= 4 * `finalityEpochBlocks` and `bondGraceEpochs` <= `bondGraceMax`;
- with `swapHeight`: `timedHeight`, `feeHeight` and `strictBlockHeight` <= `swapHeight`; `network` has at most 32 UTF-16 code units, so that a claim with the longest secret fits into a transaction; at `swapHeight` and at every later entry `swapMinBlocks` <= `swapMaxBlocks` and `swapMin` >= minFee;
- with `proberSetHeight`: `scoreHeight` <= `proberSetHeight`;
- with `proberRecordHeight`: `proberSetHeight` <= `proberRecordHeight`; and, at that height and at every later change of `params`, of `proberSchedule` or by `blockLimitHeight`, if `blockLimitHeight` is in force there: number of different probers
  * (2 * `proberNodesMax` + 2000) <= floor(`blockMaxBytes` / 4).

`strictBlockHeight` at or below H is needed because RandomX covers the value of the nonce and the hash its spelling (`5` or `5.0`). Without the strict form one proof of work has several block hashes, and the hash decides who may join a member set (10.3).
**Vectors:** `rules.json`.

## 10. Finality v2: records, sets, finals

From H on blocks can carry signed votes of members. Votes make blocks justified and final. The finality data of a block depends only on its own chain. **Votes outside blocks count nowhere in this part.**

### 10.1 Records

`oylar` is a non-empty array. Each entry is one of these objects, with exactly these keys (their order is free, but hashed) and only strings as values (`oylar-format`):

- `{"tur":"oy","adres":<voter>,"oy":<vote text>,"imza":<signature of the vote text>}`
- `{"tur":"kanit","adres":<voter>,"oy1":<vote text>,"imza1":<signature>,"oy2":<vote text>,"imza2":<signature>}`: evidence, two votes of one voter

**Vote text:** `kilit2|<root>|<target height>|<target hash>|<source height>|<source hash>`. Exactly six fields. The root is `0` or 64 lower-case hexadecimal characters. Heights are plain decimal numbers without leading
zero, at most 15 digits, and the target height is above the source height. Hashes are 64 lower-case hexadecimal characters, with one exception: the source hash is `0` if the source height is 0 and the root is `0`.
(The form alone also accepts source hash `0` at height 0 with another root; such a source is on no chain.) A text of another form makes the block invalid (`oylar-format`).

The records are applied in this order: every `oy` in array order, then every `kanit` in array order.

### 10.2 Start checkpoint

S is the root if H = 1, otherwise the block named by `finalityV2Start`, with a height below H. From H on a block whose chain does not contain S is invalid (`v2-start`). Below H such a chain is valid. S is justified and final (normal) without
votes, and counts as decided at its own height. Between S and H there are no records.

### 10.3 Epochs and member sets

Epochs count from H: epoch(x) = floor((x - H) / E), and 0 for every height below H.

| Epoch e | Heights | Snapshot: the block at height |
|---|---|---|
| 0 | H to H + E - 1 | S |
| 1 | H + E to H + 2E - 1 | S |
| 2 and more | H + eE to H + (e + 1)E - 1 | H + (e - 1)E |

**Candidates** in a state: the identities with an effective `mesaj` score of at least 0.6 and, once bonds are required on the branch (11.4), a locked bond.

The set of epochs 0 and 1 is all candidates in the state after S. With H = 1 that set is empty. For e >= 2, with the snapshot block Q at height q, the set of e is computed in Q from the set of e - 1, with the parameters of height q:

1. **Excluded:** every identity with a `kanit` on the chain up to and including Q.
2. **Inactive**, only if q - L >= H: every identity without an `oy` record of its own in a block at one of the heights q - L + 1 to q. Votes for activity (10.4) count too. This applies to members and to candidates outside the set alike.
3. **Wanted** = candidates in the state after Q (6, step 6), without the excluded and the inactive.
4. **delta** = max(`finalityChangeMin`, floor(n * `finalityChangeBps` / 10000)), n the size of the set of e - 1, before anybody leaves.
5. Of the members that are not wanted the first delta leave. Of the wanted that are no members the first delta join. The others wait. At the next snapshot all is computed anew.

**Order** (both lists): by rank, lowest first. rank = `sha256(hash of Q || address)`, over 152 ASCII bytes: 64 characters of the hash, then 88 of the address. Once bonds are required, joiners go by the height of their bond first and by rank among
those of one height, and leaving has another rule (11.4).

A set with fewer than `finalityMinMembers` members has no majority at all.

**Sets that are gone.** A block at height h is judged with the sets that exist after its parent. With c = epoch(h - 1), these are the set of epochs 0 and 1, and those of the epochs e >= 2 with c - K <= e <= c + 1. Older sets count as empty.

### 10.4 Checks of the records

A block at height h with parent p. All parameters are those of height h.

**`oy`**, in this order:

1. The root is this chain's (`oy-root`).
2. The target t is an ancestor of the block (so at most at height h - 1), at or above H (`oy-target`).
3. t is above the highest final of the chain up to p (`oy-final`).
4. The source s is an ancestor of t, at or above S (`oy-source`). It need not be justified.
5. The chain, this block included, has no earlier `oy` of the same voter for the same target height (`oy-repeat`).
6. The signature is valid (`oy-signature`).
7. If the voter is in at least one of the **sets of the link** (10.5), it is a *member vote*. Otherwise it is an *activity vote*, which counts for no link, and:
   the voter is a candidate in the state before (`oy-member`); it is not excluded by a `kanit` on the chain up to p (`oy-excluded`); the chain has no other activity vote of it in a block of the same epoch, epoch(h)
   (`oy-activity-repeat`); the block has at most `finalityActivityPerBlock` activity votes (`oy-activity-limit`).

A member with a `kanit` against it stays a member, and its votes count, until it is out of the set.

**`kanit`**, in this order:

1. Both roots are this chain's (`kanit-root`).
2. Both signatures are valid signatures of `adres` (`kanit-signature`).
3. The two votes are **slashable** (`kanit-not-slashable`): a *double vote*, the same target height and any difference in the rest, also only in the source; or a *surrounding vote*, one with source height below and target height above those of the
   other: s1 < s2 and t2 < t1. Whether the blocks they name exist is not asked.
4. The chain, this block included, has no earlier `kanit` against the identity (`kanit-repeat`).
5. The identity has a bond, locked or unbonding, in the state before. Or it is a member of the set of epoch(h), or of the set of epoch(height of s) for one of the two sources s that is an ancestor of the block at or above S (`kanit-member`).

Effect: the identity is excluded from all sets that are computed from this block on, for ever, and can never bond again; its bond is slashed (11.3).

### 10.5 Justified and final

**Sets of a link** s -> t. If epoch(t) - epoch(s) + 1 <= K: the sets of all epochs from epoch(s) to epoch(t). Otherwise only the set of epoch(t): the **escape**, the way back after a permanent loss of members.

**A link passes** if s is justified, the height of s is not below that of the highest final at or below t, and in **each** of its sets more than two thirds of the members have voted for exactly this link: votes * 3 > members * 2, in a set of at least
`finalityMinMembers`. Votes for the same target from different sources are not added together. The votes are the member votes in the blocks of the chain, this one included.

**t becomes justified** when a link to it passes. **s becomes final** when the link from s to its direct child passes. Both are permanent on the chain.

After the records of a block, this is evaluated in rounds:

1. Round 1 looks at the links that got a member vote in this block, in ascending order of source height, source hash, target height, target hash.
2. All links of a round are judged against the state at its beginning. Links that already passed, and links whose target is justified and that would not make their source final, are passed over.
3. Then the passing links are applied in the order of the round: first every target becomes justified; a target with several passing links keeps the **first** one as its justification. Then the sources become final.
4. The next round looks at all links with member votes whose source became justified in this round: source by source in the order in which they became justified, the links of one source in ascending order of target height, then target hash. It ends when no link
   passes.

### 10.6 Marks

When f becomes final in the block at height h, let g be the highest final below f. f is **RECOVERY** if

- height of f - max(height of g, H) >= E (finality had stalled), or
- going back from f along the justifications (f's link, its source's link, and so on, until a source at or below g) a link is met that passed through the escape.

Otherwise it is **normal**. The mark never changes. No guarantee rests on a RECOVERY final. f is *decided* in the block at height h.

A block below or at a final has the mark of the first final at or above it: "kilit" if that is normal, "recovery" otherwise; above the highest final it is open.

**Vectors:** `finality.json`, `chain-finality.json`, `chain-records.json`, `chain-late.json`, `chain-surround.json`, `chain-mixed-*.json`.

## 11. Bonds

From `bondHeight` on. One bond per identity; each member still counts as one. A bond has an amount, the height at which it was made, and, while it is unbonding, the height at which it returns. *Locked* means not unbonding.

### 11.1 `uye-ol`

`ucret` >= minFee (`fee`). The sender has no `kanit` against it on the chain up to the parent (`bond-excluded`), has no bond (`bond-exists`), and its balance covers `bondAmount` + `ucret` (`balance`). `bondAmount` is taken from the balance; a later change of the
parameter does not change the bond.

### 11.2 `uye-cik`

`ucret` >= minFee (`fee`), covered by the balance (`balance`). The sender has a bond (`no-bond`) that is not unbonding (`bond-unbonding`). It returns at the end of block h + `bondUnbondBlocks`, with the value of height h.

### 11.3 Slashing and return, at the end of a block

For each `kanit` in the order of the records, if the identity has a bond (also one made in this block), with A its amount and the parameters of height h:

- cut = floor((A * `bondSlashBps` + 9999) / 10000), rounded **up**;
- to the miner: floor(cut * `bondSlashRewardBps` / 10000), rounded down, added to the balance of `kazan`. It is not in `odeme`;
- cut - that part leaves the supply; A - cut stays in the bond;
- a locked bond starts unbonding and returns at h + `bondUnbondBlocks`; one that was unbonding keeps its height.

After that every bond whose height of return is at or below h goes to its identity's balance. So evidence in the block of the return still slashes; one block later it does not.

### 11.4 When bonds are required

For the first epochs after `bondHeight` scores alone decide, so that members have time to bond. The *grace* ends on a branch in the first snapshot block q >= `bondHeight` with

- q - `bondHeight` >= `bondGraceEpochs` * E and at least `finalityMinMembers` candidates with a locked bond and without `kanit`, or
- q - `bondHeight` >= `bondGraceEpochs` * E and q - `bondHeight` >= `bondGraceMax` * E,

with the parameters of q. `bondHeight` need not be the start of an epoch. The grace never comes back, also if few bonds are left.

From that snapshot on, step 5 of 10.3 is: every member of the set of e - 1 without a locked bond, or with a `kanit` up to q, leaves **at once, outside delta**. Of the others that are not wanted (score, inactivity) the first delta leave, by rank. Of the wanted that
are no members the first delta join, by height of their bond, then by rank. delta is still computed from the size of the set of e - 1. Bonds are read after the transactions of Q and before step 7 of section 6.

An identity that sends `uye-cik` in block h is so a member up to h + 2E - 2 at the latest, and its bond stays until h + 4E at the earliest: evidence always has at least W = 2E blocks after the last height of membership.

**Vectors:** `bonds.json`, `chain-finality.json`, `chain-mixed-*.json`.

## 12. Parameters

Values that `params` can change from a height on (9.1). All are integers. Reasons for the defaults: PROTOCOL.md, "Parameters". **Vectors:** `parameters.json`.

| Name | Default | Range | Unit | Used from | Section |
|---|---|---|---|---|---|
| `blockMaxTxs` | 1000 | 1 to 100000 | transactions | `blockLimitHeight` | 3.4 |
| `blockMaxBytes` | 1000000 | 10000 to 100000000 | bytes | `blockLimitHeight` | 3.4 |
| `nameCommitMinAge` | 3 | 1 to 10000 | blocks | `nameCommitHeight` | 5.4 |
| `nameCommitMaxAge` | 1440 | 2 to 1000000 | blocks | `nameCommitHeight` | 5.4 |
| `nameDepositBps` | 1000 | 0 to 10000 | 1/10000 of the price | `nameCommitHeight` | 5.4 |
| `nameCommitsPerSender` | 20 | 1 to 1000 | commitments | `nameCommitHeight` | 5.4 |
| `nameGraceBlocks` | 10080 | 0 to 1000000 | blocks | `nameCommitHeight` | 5.4 |
| `proberNodesMax` | 5000 | 1 to 20000 | nodes | `proberRecordHeight` | 7.4 |
| `proberNodeIdle` | 10080 | 1 to 1000000 | blocks | `proberRecordHeight` | 7.4 |
| `proberNodeIdleRounds` | 50 | 2 to 100000 | records | `proberRecordHeight` | 7.4 |
| `finalityEpochBlocks` | 720 | 2 to 1000000 | blocks | H | 10 (E) |
| `finalityCheckpointEvery` | 1 | 1 to 1 | blocks | H | every block is a checkpoint |
| `finalityInactivityBlocks` | 1440 | 2 to 1000000 | blocks | H | 10.3 (L) |
| `finalitySpanEpochs` | 3 | 1 to 1000 | epochs | H | 10.5 (K) |
| `finalityChangeBps` | 2500 | 0 to 10000 | 1/10000 of the set | H | 10.3 |
| `finalityChangeMin` | 1 | 0 to 1000 | members | H | 10.3 |
| `finalityMinMembers` | 3 | 1 to 1000 | members | H | 10.3, 10.5, 11.4 |
| `finalityActivityPerBlock` | 16 | 0 to 1000 | votes | H | 10.4 |
| `bondAmount` | 1000000000 | 1 to 100000000000000 | units | `bondHeight` | 11.1 |
| `bondUnbondBlocks` | 2880 | 8 to 100000000 | blocks | `bondHeight` | 11.2 |
| `bondSlashBps` | 5000 | 1 to 10000 | 1/10000 of the bond | `bondHeight` | 11.3 |
| `bondSlashRewardBps` | 500 | 0 to 5000 | 1/10000 of the cut | `bondHeight` | 11.3 |
| `bondGraceEpochs` | 2 | 0 to 1000 | epochs | `bondHeight` | 11.4 |
| `bondGraceMax` | 8 | 0 to 1000 | epochs | `bondHeight` | 11.4 |
| `swapMin` | 100000000 | 1 to 100000000000000 | units | `swapHeight` | 5.6 |
| `swapMinBlocks` | 60 | 1 to 1000000 | blocks | `swapHeight` | 5.6 |
| `swapMaxBlocks` | 10080 | 1 to 1000000 | blocks | `swapHeight` | 5.6 |
| `swapMaxTime` | 604800000 | 60000 to 31536000000 | ms | `swapHeight` | 5.6 |
| `swapReturnsPerBlock` | 1000 | 1 to 100000 | locks | `swapHeight` | 5.6 |

---

# Part B. Which chain a node follows

Nothing in this part makes a block invalid. It decides between valid ones. Nodes that know the same blocks come to the same tip, with the exceptions that are named.

## 13. Fork choice

### 13.1 Total work, and how far back

The total work of a block is the sum of the work (4.1, 4.3) of all blocks from the first one to it, added from the first on as doubles and compared as doubles. The root has 0.

A node keeps the state of blocks down to `stateDepth` blocks below its tip, or down to the last final of section 15 if that is higher. States are kept from the height `tip - stateDepth` on, that one included. That is the least a node keeps. It can keep the state of a lower block on a side branch a little longer, and then accepts a block on it, so nodes can differ about a fork at this limit. A block whose parent has no state is refused as `unknown-parent`. That is no judgement of the block, and nothing is remembered against it. So in the ordinary way it changes only to branches that fork
within this depth. A deeper fork needs a deep resync (PROTOCOL.md, "Conflicting finals") or a new start.

### 13.2 Without finality v2, and before it

A new valid block becomes the tip if its total work is **greater** than that of the tip and its chain contains the last final of section 15. On a tie the block that came first stays, so two nodes can keep different tips until the next block.

With H set, while neither the tip nor the new block has a height of H - 1 or more: a chain that has another block than S at S's height never becomes the tip, and a tip on such a chain is left for the first block of a chain with S, whatever its work.

### 13.3 With finality v2

As soon as the tip or the new block is at height H - 1 or above, the node chooses again after every block:

1. **Leaves:** blocks at height H - 1 or above with S on their chain, whose state is kept and that have no known child with a kept state; and the tip.
2. Branches that section 14 ignores are out. If it halts the node, the tip stays.
3. **Eligible** are the tip, and every leaf whose chain contains the last final of section 15 and that the **depth rule** allows.
4. F = the highest final of the eligible leaves (at equal height the smaller hash). Only leaves whose chain contains F remain.
5. J = the highest justified checkpoint of these (at equal height the smaller hash). Only leaves on whose **own** chain J is justified remain. It is not enough that the chain contains the block J.
6. Of these the one with the most total work is the tip; on a tie the one with the **smaller hash** (as text).

So a branch with less work can become the tip if only there more than two thirds justified a higher block. While the tip is still below H - 1, a branch is taken only if it ends in the new block and has more work than the tip. A tip on a chain with another block than S at S's height
is left for a chain with S in any case, at every height, as in 13.2.

**Depth rule.** Let f be the highest final on the tip's chain and x the height of the tip. A leaf is allowed if its chain contains f, and

- it has the same block as the tip's chain at height x - E (always true if x <= E), or
- its highest final is above f and none of its finals above f is RECOVERY.

An operator can lift this rule for a node (`--allow-deep-reorg`).

**Votes.** A member votes for the tip chosen here, with J as the source. It never signs two votes for one target height, nor one that surrounds or is surrounded by an earlier one. What a node does when it does not know its earlier votes is in PROTOCOL.md, "Finality records".

## 14. Conflicting finals

Two finals conflict if neither is an ancestor of the other. If fewer than a third of every member set break the voting rules, that needs a RECOVERY final after the fork.

**A node never revisits a final older than W; conflicts within W are judged by the halt rule.** W = 2E. A final is older than W when the block that decided it lies more than W blocks below the node's tip, or its `zaman` is more than W * `blockTime` before the node's clock (without `zaman` only the height counts). The highest final older than W counts.
A branch that forks below such a final is refused (`settled`), with a warning and without a halt. Within W a node judges each of the two branches by its **lowest** final above the fork, and by nothing after it:

| ours | the other | the node |
|---|---|---|
| normal | RECOVERY | ignores the other branch, warns, goes on |
| normal | normal | halts: more than 1/3 of a common member set signed conflicting votes |
| RECOVERY | RECOVERY | halts |
| RECOVERY | normal | halts; an operator decides |

The check runs at every choice (13.3), over all leaves:

1. Every leaf is compared with the branch of the tip, which is "ours". One pair that halts is enough to halt. A leaf that is ignored or `settled` is out.
2. The rest is compared in pairs, beginning with the leaf with the highest final (at equal height the smaller hash), until no two conflict.

In step 2 neither branch is the tip's: the one the tip lies on above their fork counts as "ours". If it lies on neither, a branch that alone is RECOVERY is ignored, and every other case halts. Work plays no part.

From a halt on the tip does not move, not even to its own child, as long as the node knows both branches. Blocks are still checked and stored. A halted node neither mines nor votes until an operator names a block that the chain must contain (`--finality-checkpoint`). Near the limit W clocks and tips differ, so of two honest nodes one can halt and the other refuse the branch. What a node remembers, reports and loads in these cases
is in PROTOCOL.md, "Conflicting finals". **Vectors:** `chain-halt.json`, `chain-ignored.json`.

## 15. Finality v1

In force below H, or always without H. It is not needed to check a chain file: its votes are in no block.

- **Members** of a block b: the nodes with an effective `mesaj` score of at least 0.6 in the state of b's parent. With fewer than `finalityMin` of them (3 if absent) b cannot become final.
- A vote is a signature (2.5) of the text `kilit|<hash of b>`. A node signs the first block it has as its tip at a height, and no second one at that height.
- b is final when valid votes * 3 > members * 2, each member counted once.
- A node then makes b's chain its tip if the tip's chain does not contain b, whatever the work. It never leaves the highest final by work. Only a final at a greater height replaces it, also one on another branch.

Once the tip is at height H - 1 or above these votes have no effect any more; an earlier final still holds.

---

# Part C. Network

## 16. Exchange

HTTP with JSON bodies, between nodes inside the encrypted transport of PROTOCOL.md, "Node-to-node transport (Noise)". Hashes in paths are 64 lower-case hexadecimal characters.

| Request | Answer or effect |
|---|---|
| `GET /tip` | `{ "tepe": <hash>, "yukseklik": <height> }`, with finality v2 also `"final": { "height", "hash" }` |
| `GET /block/<hash>` | the block, also of a side branch; 404 if it is not there |
| `GET /blocks/<hash>` | array: this block and its ancestors, highest first, at most 500 and about 4 MB |
| `GET /chain` | array: all blocks from the first to the tip |
| `GET /rules` | the rules file |
| `GET /time` | `{ "saat": <UNIX ms>, "version": <text> }` |
| `GET /peers`, `GET /pending` | array of addresses; array of waiting transactions (at most 500) |
| `GET /finality-votes?after=<height>` | the newest final blocks of section 15 above the height with their signatures, at most 4: `[{ "ozet", "yukseklik", "imzalar": [{ "adres", "imza" }] }]` |
| `GET /votes-of?voter=<address>` | `oy` records of one voter, at most 64 |
| `GET /probe-list/<address>` | what a prober needs for its next record (PROTOCOL.md, "Prober records") |
| `POST /block` `{ "blok": <block> }` | gives a block; `{ "sonuc": null }` or an error name |
| `POST /tx` `{ "tx": <transaction> }` | gives a transaction; the same answer |
| `POST /finality` `{ "ozet", "adres", "imza" }` | a vote of section 15 |
| `POST /vote`, `POST /evidence` | an `oy` or a `kanit` record of 10.1 |

**A pushed block has a limit of its own:** a node reads a `POST /block` body of at most `blockMaxBytes` + 4,096 bytes (the largest value in force at or after `blockLimitHeight`), at least 262,144 (256 KB) and at most 9,437,184. Without
`blockLimitHeight`, and with older programs always, it is 256 KB. A larger valid block is refused there (`too-large`, HTTP 400) and arrives only when the other node sees the new tip and fetches it, so it spreads more slowly.

**Transactions with numbers that are no plain integers** (2.1) are not taken into a node's queue (`format`) and not put into the blocks it builds, at any height. Below `strictBlockHeight` a block that holds one is still valid.

A `POST` between nodes also carries `kimden`, the sender's own address `http://<host>:<port>`. A node that gets a block with an unknown parent asks the sender for the parents, one by one, down to a block whose state it has, checks their hashes on the way, and
then adds them from below. All of this is node behaviour and can change without a change of the rules.

Mail, messages and sites never enter a block; PROTOCOL.md describes them. The work stamps that nodes ask for there have vectors too. **Vectors:** `stamps.json`.

---

## 17. Not specified

- **RandomX itself** is defined by its library and that library's documents.
- **Values that no chain can have**, such as amounts near 2^63.

# Threat model

What JJ tries to protect, against whom, what it does not protect, and which risks are accepted for now. It describes the code in
this repository. The rules themselves are in [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md). To report a weakness, see [`SECURITY.md`](SECURITY.md).

## Read this first

- **No outside audit has been done**, neither of the code nor of the protocol design.
- **There is no public network.** A private chain run by the author exists and has only ever run on private machines. Its coins
  and those of the test network are test coins without value. A main network, if there is one, starts from its own first block,
  announced beforehand, and nothing of the earlier chains is carried over to it. Arguments that need many independent
  participants do not hold yet, and neither do arguments that need widely spread coins.
- **Probers will be few at first**, and probers decide which nodes count (see [Probers](#probers)).
- JJ is experimental. Do not keep anything on it that you cannot afford to lose, and do not use it where a leak could put a person
  in danger.

Many rules start at a height set in the network's rules file. **A network that does not set a key does not have that protection.**
Read the rules of the network you use (`GET /rules`, or `kural` in `/status`) before relying on anything below.

| Protection | Rules key |
|---|---|
| Finality v2: votes, slashing evidence, RECOVERY marks, halt rule | `finalityV2Height` |
| Bonds for finality members | `bondHeight` |
| One score per prober, median of all probers | `proberSetHeight` |
| Names are registered through a hidden commitment first | `nameCommitHeight` |
| Limits on transactions and bytes per block | `blockLimitHeight` |
| A block holds only fields that its hash covers | `strictBlockHeight` |
| Node-to-node encryption is mandatory | `p2pEncryption: "require"` |

Finality v2 and bonds have only been active on test networks.

## What is protected

| Asset | Protected by | Not protected against |
|---|---|---|
| Coins and names | Ed25519 signatures, sequence numbers, every node checks every rule | theft of the key, loss of the 24 words |
| Order and history of blocks | RandomX proof of work, then finality | a majority of the hash power, for blocks that are not final |
| Text of mail and messages | end-to-end encryption to the recipient's mailbox key | theft of the recipient's seed, also later; the recipient publishing it |
| Who writes to whom, and when | little: only the sender is hidden, inside the encryption | anyone watching tags, times and sizes; the node you use |
| Site files | a list of file hashes signed by the owner | the owner publishing something harmful |
| Traffic between nodes | Noise encryption, pinned identities | traffic analysis, blocking, the first contact |
| Traffic between a wallet or browser and a node | nothing: plain HTTP | anyone on the path |

## Who is considered

| Who | Can | Cannot |
|---|---|---|
| Anyone on the internet | send transactions, votes and blocks; create any number of addresses and node identities | spend another address's coins, add blocks without work |
| A miner | choose which transactions and votes enter its blocks and in which order, throw its own blocks away | make an invalid transaction valid, create coins beyond the reward |
| A majority of the hash power | censor transactions, replace blocks that are not final, keep votes out of blocks | spend other people's coins; replace a block that a finality v2 node has seen become final |
| A finality member | vote or stay silent | finalize alone; with finality v2, sign conflicting votes without leaving evidence |
| A prober | raise or lower node scores (see [Probers](#probers)) | spend coins, change names or blocks |
| Someone on the network path | see, delay or block traffic; read and change plain HTTP | read Noise traffic, forge signed content |
| The node your wallet uses | see your requests and IP address, hide or delay data, give wrong answers | sign for you, read your mail |
| A site owner | run scripts in your browser, ask your wallet for something | get a signature or a payment without your approval in the wallet |
| A name owner on another network | bind the name to a JJ address | bind a name it does not hold |

Not considered: malware or another person with access to your account on the machine, a broken operating system, and weaknesses in
the cryptographic primitives themselves.

## Consensus and proof of work

**Transactions.** Signatures are checked strictly: canonical keys, no weak keys, one form of signature. Each address has a sequence
number, so a transaction runs once. On a named network with `networkSigHeight` every transaction carries the network's name and
cannot be replayed on another one.

**RandomX.** From `randomxHeight` on, blocks are mined with RandomX. It is made for ordinary CPUs. That keeps special hardware out,
but not rented servers or botnets. Monero uses RandomX too, so far more suitable hash power than JJ has exists elsewhere.
**On a small network a majority is cheap.** Until a block is final, treat its transactions as reversible.

**Difficulty and timestamps.** Difficulty follows the last 20 blocks. Their time counts as at least a quarter and at most four times
the target. A block must be later than its parent and at most 3 minutes ahead of the network clock (2 hours before `timeHeight`).
Moving time forward therefore gains a few minutes, once. Miners who stamp every block just after its parent raise the difficulty and
slow the chain until honest blocks return. The measured limits are in PROTOCOL.md, "Timestamp games and the node clock".

**Node clock.** A node corrects its clock by the median of its peers, by at most 10 minutes. If two or more peers answer and the
median is further away, the node stops producing blocks and warns. Dishonest peers can move a node's clock by up to 10 minutes or
stop it from mining, not more.

**Block limits.** With `blockLimitHeight`, a block holds by default at most 1000 transactions and 1,000,000 bytes.

**Accepted.** Miners see the queue and choose the order. A majority can censor. There is one implementation, so a bug in it is a bug
in every node.

## Finality

### The rule before finality v2

Nodes with a high enough message score sign the first block they see at each height. A block with signatures of more than two thirds
of them counts as final. There is no penalty for signing two branches and no argument that conflicting finals are impossible. Treat
it as a helpful sign, not as settlement.

### Finality v2

**The claim.** If two conflicting blocks are final, at least one of these is true:

1. more than one third of a member set that both branches share signed pairs of votes that prove it broke the rules;
2. at least one branch went through a final marked RECOVERY after the fork.

So while fewer than one third of every member set break the voting rules, conflicting finals need a RECOVERY. Delay, partitions and
miners who leave votes out do not change this. The argument is in [`src/finality.rs`](src/finality.rs). It has been tested and
simulated. It has not been formally verified or reviewed by outsiders.

**Small networks.** More than two thirds of the set must vote. A member is an identity, and several may belong to one person.

| Members | Votes needed | May be silent |
|---|---|---|
| fewer than 3 | nothing becomes final | |
| 3 | 3 | 0 |
| 4 | 3 | 1 |
| 5 | 4 | 1 |
| 6 | 5 | 1 |
| 7 | 5 | 2 |

With three or four members, one or two machines stop finality. A network that depends on finality should have at least five members,
run by at least three operators.

**Finality can stop.** Members may be offline, and miners may leave votes out. The chain then goes on without new finals, and what
was final stays final. Nodes warn after half an epoch (about 6 hours by default).

**RECOVERY.** The next final is marked RECOVERY when finality has stood still for an epoch or longer (720 blocks, about 12 hours), or
when it returns only because silent members were removed from the set. **The claim above does not cover a RECOVERY final.**
`/confirmed?h=<height>` gives the mark of one block:

| Mark | Meaning for a payment |
|---|---|
| `open` | not final, can be reversed |
| `recovery` | final for this node, but another part of the network may have finalized something else; check with people you trust |
| `kilit` | final, and the claim applies |

**Conflicting finals.** A node that has verified two such branches looks at the first final of each one above their fork.

| This node's branch | The other branch | The node |
|---|---|---|
| normal | RECOVERY | ignores the other branch, warns, goes on |
| normal | normal | halts |
| RECOVERY | RECOVERY | halts |
| RECOVERY | normal | halts |

A halted node stops mining and voting but still answers requests. The total work of both branches is shown for information and
decides nothing. Evidence of broken voting rules found in either branch is submitted in every case.

The first row exists because of this attack. A group with fewer than one third of the members, but at least three, stops voting in
public and votes only on a private branch that it mines itself. On that branch everyone else looks inactive and is removed step by
step, until the group is a large enough part of the set and its finals start again as RECOVERY. Nobody signed two conflicting votes,
so no bond is lost. A node whose own first final is normal ignores that branch, and the public finals stay as they are.

**When a node halts,** it needs a person:

1. Do not just restart it. Read the message: it names the fork, both first finals and both tips.
2. Find out from operators you trust, outside the network, which chain is the public one. Compare a block hash just above the fork.
3. Restart with `--finality-checkpoint <hash of a block of that chain above the fork>` and `--peers` on that chain, as README.md
   describes. Keep `kimlik.json`, `oy-kaydi.jsonl` and `vote-log-marker.json` in place.

**After a long partition** a node loads the other side's chain as a whole, verifies it and applies the table above. It never revisits a
final older than two epochs (about a day): a branch that forks below one is refused with a warning. Two sides that both finalized through
RECOVERY and meet later than that stay split until operators choose. Near the limit one honest node can halt while another only warns. A
node that joins and first meets a private branch can stay on it if it learns of the public chain too late. README.md has the steps.

**Start checkpoint.** The rules name one existing block S and a later height from which finality v2 applies (`finalityV2Start`,
`finalityV2Height`). From that height on, a chain without S is invalid. The first two epochs use the members at S, so whoever picks S
also picks them. Operators should check the block and its members before they install the rules file. Starting a new network at
height 1 is possible, but it has no members at first and its first final is RECOVERY. Use that for tests only.

**Weak subjectivity.** A node that is new, or was away for a long time, cannot tell from the data alone which of two histories was
the public one. Keys of former members can still sign old heights. The program can check a signed checkpoint and then never follows
a chain without that block (see [Joining a network](#joining-a-network)). **There is no checkpoint key and no listed network yet**, so today give such a
node `--peers` you trust, and compare a recent final block with an operator you know.

**Change of the set.** The set changes once per epoch. By default at most a quarter of it (at least one member) joins, and at most as
many leave for a low score or inactivity. When more are waiting, the order comes from the hash of the snapshot block and the address;
once bonds are required, the older bond joins first. Nobody can prepare an address that fits. The miner of the snapshot block can
throw blocks away to try for another order, and pays with a full proof of work and a lost reward each time. That can favour an ally.
It cannot remove a member that is still wanted, and the claim does not depend on it.

**Restored nodes and vote logs.** A member writes every vote to `oy-kaydi.jsonl` before sending it, so that it never contradicts
itself. A restored log lacks the votes sent after the backup. The node notices a restored, missing or old log by a marker file that is
never in a backup, and then does not vote until its new votes cannot contradict a forgotten one. This does not cover every case: a
forgotten vote that no peer has, far above everything the node can see, stays unknown to it. **With a bond at stake, retire the identity
instead of restoring it, and never run one identity in two places.** Contradicting votes exclude the identity for good, and with bonds they
cost half the bond. In a set of three or four members, one or two excluded identities can stop finality until others join.

## Bonds

With `bondHeight`, and after a grace period, a member must also lock a fixed amount (10 JJ by default, a test value). Proven
contradicting votes cost half of it, and the identity can never join again. The bond stays locked long enough that evidence has at
least two epochs (about a day) to arrive after the last height of membership.

What a bond does not do:

- It gives no more weight; every identity counts once. It does not stop one person from running several bonded identities.
- It does not punish silence, censorship or wrong probe results.
- It deters only as far as the amount hurts. Where few addresses hold most coins, those holders can bond many identities.
- After the bond is returned, the key can still sign for old heights. A node that saw the final blocks is not affected. A new node
  needs a source it trusts.

**The private chain has no bonds.** Bonds mean little until coins are widely spread. Membership there rests on the prober
procedure in [`docs/PROBERS.md`](docs/PROBERS.md).

## Probers

Probers test whether nodes relay messages, store mail, serve sites and answer name lookups, and write the results to the chain. The
chain cannot show that a result is wrong: it is the prober's word. The message score decides who is a candidate for finality. The
scores also decide who shares the half of the block reward that does not go to the miner.

With three probers and `proberSetHeight`, the effective score is the middle one of three:

| Dishonest probers (of 3) | What they can do |
|---|---|
| 1 | Nothing alone, as long as the two others report and agree. If the two disagree, the dishonest one decides. If one other is silent, its last results keep counting, and for a node it never tested it counts as "not good enough". The dishonest one can then keep a new node out, or keep a node in that has stopped working. |
| 2 | Decide every score: bring their own identities in, push others out (at the pace of the change limit), direct the service share of the rewards, or leave too few members and so stop finality. |
| 3 | The same, and nobody is left to contradict them in public. |

- From `proberRecordHeight` on, a prober's scores for a node it has not tested for a week (and 50 of its own records) are deleted; it then counts as 0.5, "not good
  enough". Leaving a node out is so a slow way to do what a failed result does within five rounds, and nothing more: it cannot lift a node over the threshold or touch another prober's scores.
  Probers that are silent delete nothing: whoever takes two of three offline freezes the scores, as before, and pushes nobody out.
- Without `proberSetHeight` there is one shared score, and **any single prober can do what the second row says.**
- With bonds, a dishonest majority of probers cannot bring in an identity without a bond. It can still keep everyone else out. If it
  has enough bonded identities of its own, they can become the whole set. Bonds make this cost something, and make contradicting votes
  punishable. They do not make it impossible.
- Probers cannot take coins, names or mail.
- **Three keys held by one person are one prober.** The code cannot see who holds a key. Independence comes only from the procedure.

The prober list is part of the rules. If a key is lost or misused, operators must install new rules; see `docs/PROBERS.md`.

## Names

- With `nameCommitHeight`, a new name needs a hidden commitment with a deposit first, so reacting to a registration in the queue is too
  late. Without it, a registration is visible before it is in a block, and someone else can take the name.
- A majority of the hash power can hold back a registration until its own commitment for the name is usable. Accepted.
- A name expires after 525,600 blocks (about a year). With `nameCommitHeight` only the owner can renew it for another 10,080 blocks
  (about a week). After that anyone can take it, and mail, sites and payments for the name follow the new owner.
- Names may look alike (`rn` and `m`, `0` and `o`). Nobody checks identities or trademarks. For larger amounts, compare the `jj1...`
  address.

## Names from other networks

A node can read names from ENS, Basenames, Kaia Name Service, Unstoppable Domains and Solana Name Service, if its operator configures
endpoints for them. The owner signs the binding with the wallet of that network. Bindings are not on the chain: every node checks for
itself.

| Risk | Detail |
|---|---|
| Lying endpoint | An answer counts when more than half of the configured endpoints agree. A single endpoint decides alone, and the node warns at start. Use several from different operators, over https. |
| Transfer on the other network | Owners are checked again every 10 minutes by default. Mail and payments sent in between reach the previous owner. |
| Endpoint not reachable | The binding is kept and shown as not verified. After 6 failed checks in a row (about an hour) it is suspended, and the wallet refuses to send to it. |
| Binding read from the disk | After a start a name resolves only when its owner has been read again. A node without an endpoint for that network does not resolve it. |
| Nodes disagree | Nodes with other endpoints, or none, can give other answers for the same name. |
| The other network | Its bugs, its contract owners and its own name rules apply. |

## Mail and messages

Each mail is encrypted to the recipient's mailbox key (X25519, HKDF-SHA256, AES-256-GCM), with a new sender key every time. The sender
signs inside the encryption, so nodes can read neither the text nor the sender.

Not protected:

- **No forward secrecy against a leak of the seed.** All mailbox keys come from the 24 words, including those of past 30-day periods.
  Whoever gets the words can open every old mail that anyone kept. Nodes drop mail after 30 days and messages after 7, but nothing
  forces anyone to delete a copy. The wallet in this repository opens the seed for every read, so the separate period keys do not help
  if the keystore and its password are stolen.
- **Metadata.** Nodes store the tag, time and size of each envelope, and give envelopes to anyone who asks for a tag. The tag is computed
  from the public mailbox key and, for messages and newer mailboxes, the day. Anyone who knows an address can compute its tags and count
  its mail. Older mailboxes have one constant tag.
- **The node you use** sees your IP address, whose mailbox key you ask for, what you send and which tags you read.
- **Size.** Padding to fixed sizes is off by default, because older wallets cannot read it. It is used when the recipient's mailbox
  announces support, or with `--pad 1`. Without it the size gives away the length of the text.
- **Work stamps** cover the tag and the whole envelope, so each envelope costs work of its own. A stamp shows that work was done. It
  says nothing about who sent the envelope or whether it can be opened, and it only slows down someone with much computing power.
  A mailbox holds 500 mails, so whoever does the work 500 times can fill one until the mails expire.
- **No deniability.** Mail is signed. The recipient can show others that you wrote it.
- **Older mail format.** It does not name the recipient inside the signature. There, a valid signature does not prove that the mail was
  meant for you.
- **Delivery is not guaranteed.** Nodes have limits, and can drop or hide mail.

## Network

**Between nodes: Noise** (`Noise_XX_25519_ChaChaPoly_SHA256`). A node's identity key signs its transport key, and the network is part of
the handshake. After the first contact a node remembers the peer's identity and key (`peer-ids.json`).

| Attacker | With `require` | With `prefer` |
|---|---|---|
| Passive observer | sees addresses, sizes and times, and that JJ is spoken | the same; traffic with older nodes is readable |
| Active, against a known peer | cannot pose as it and cannot force plain HTTP; can block it | the same |
| Active, at the first contact | can pose as the peer (trust on first use) | the same, or can answer as an old node would and get **plain HTTP** |

- Networks created with this software write `require` into their rules. `prefer` exists for the older private chain. Operators there can
  protect the first contact with `--peers <identity>@http://host:port`, or use `--p2p-encryption require` once their peers support it.
- Noise proves that a peer holds a key, not that it is honest. New identities are free. The sender address inside a request is only a
  claim, so a node contacts an address itself before it takes it as a peer.
- There is no key rotation. If a node loses its transport key, peers refuse the new one until they delete the old entry or 30 days pass
  without contact.
- Noise does not hide which nodes talk to each other.

**Rules.** A new node needs the rules file, or its hash (`--rules-hash`), from someone you trust. The older private chain is the exception:
a node that joins it with `--peers` alone takes the rules unchecked over plain HTTP. Use `--rules-hash` there too.

### Joining a network

| Attacker | What stops it | What does not |
|---|---|---|
| Serves other rules | the rules hash, from the program or from a person | a wrong hash given to you by the attacker |
| Serves another chain with the same rules, with more work or its own finals | a signed checkpoint: not one block of it is taken | nothing, on a network that is not in the list or with `--trust-peers-from-genesis` |
| Branches off above the checkpoint | work and finality, as for every node. So a recent checkpoint matters | an old checkpoint and only dishonest peers |
| Offers its own list, key or checkpoint | none of them can be given to the program from outside; a checkpoint needs a checkpoint key | a changed program: check the release signature |
| Talks you into `--trust-peers-from-genesis` | a valid checkpoint is used in spite of it | you, when there is none |
| Holds a checkpoint key | nothing: it can name any block, for new nodes. Nodes whose chain already reaches that height stop (`CHECKPOINT CONFLICT`); one that is below it goes over, and says so (`BRANCH LEFT`) | |
| Holds only a release key | it signs no checkpoint: the roles are separate lists. At first one key is planned for both roles, and then this does not help | a forged release |

**The signer** of a checkpoint says which history is the public one. That is trust in the maintainers, the same as in the program itself. It decides nothing
for blocks after the checkpoint and nothing for a node that already follows the chain.

**The setup page** listens on 127.0.0.1 while the setup runs. A web page in the same browser cannot use it: requests need a token that is given once for the key
in the address, the right `Host` (against DNS rebinding) and our own `Origin`. Another program of the same user can read the key from the terminal or the
command line of the browser; such a program can do worse anyway. The page asks for no secret and cannot touch a folder that is not empty. `join.json`
is not signed: whoever can write it can also replace the chain file beside it.

**Wallets and browsers: plain HTTP.** Anyone on the path sees which addresses, names, mailboxes and sites you ask about and what you send,
and can change the answers. Signed content cannot be forged, but it can be held back or replaced with an older version. Balances and name
lookups are not signed at all. Between a wallet and a node on the same machine none of this leaves the machine. Do not use a wallet with
a remote node over a network you do not control. Operators can put a TLS proxy in front of the public port for browsers. The wallet in
this repository speaks only `http://`, so for a remote node it needs a tunnel such as SSH or a VPN.

**Eclipse.** If all peers of a node belong to one attacker, the node sees only what the attacker shows it. It can miss blocks or follow a
chain that the attacker mined. Therefore a node:

- keeps the peers it chose itself (at least 8, if it finds them) apart from peers that announced themselves;
- takes peers it found from different address ranges;
- remembers two working peers for the next start;
- warns when no block arrives for a long time, or when all chosen peers are in one range.

This raises the cost; it does not exclude the attack. A small network may not have 8 honest peers in different ranges. Give `--peers` you
trust.

**Flooding.** The public port limits connections and requests per address and connections in total. An attacker with many addresses can
still take a small node offline.

## Sites and the gateway

- **A site is a program by a stranger in your browser.** Nodes check that the files match the owner's signature, not what they do. A site
  can load things from the internet and so learn your IP address.
- Each site has its own origin, `http://<name>.jj.localhost:<port + 10>/`, and the gateway listens only on the own machine. Sites under
  `/s/<name>/` on the node's port run in a browser sandbox.
- **Wallet requests.** A site can ask for your address, your mail, a mail to send, a payment or a signature. The node only passes the
  request on and holds no wallet key or password; the wallet has to ask the user. A signed text includes the site's name and cannot be
  used as a transaction. Read what you approve: **approving a request to read mail hands the opened mail to the site.**
- Nodes store and serve the files of every site whose owner keeps the required balance. There is no option to refuse single sites.
  Operators should know the law where they live. Deleting files on one node does not remove a site from others.

## Wallet and keystore

- The keystore holds the 24 words, encrypted with AES-256-GCM under a key made from the password (scrypt, N = 32768, r = 8, p = 1). The
  addresses in it are readable.
- Whoever copies the file can try passwords offline. The wallet asks for at least 8 characters; use a long passphrase.
- Whoever has the 24 words has everything: coins, names and all mail. Nobody can reset them. Without the words, a forgotten password means
  that everything is lost.
- While the wallet runs, the key is in memory, and malware on the machine can take it. Hardware wallets are not supported.
- **The wallet trusts its node**, for example for balances, finality and the owner of a name. Use it with a node you run. For larger
  amounts, send to a `jj1...` address that you got another way.

## Operators

- **Keys on disk are not encrypted:** `kimlik.json` (the identity, also the key of the bond), `noise-key.json` and the prober key. The node
  does not restrict their file permissions. Let only the node's user read the data directory and its backups. Keep no more coins on the
  identity than the bond and fees.
- **Backups.** The supervisor copies the node's data, with its identity, transport key and finality vote log, once a day to the same disk and
  keeps 7 days. It does **not** copy the wallet keystore; do that yourself. The vote log in a backup lacks the votes signed after it. A node
  started from a backup notices that and waits before it votes again.
- **The verified part of the chain file.** A start does not compute the proof of work again for blocks that `verified-chain.json` covers: a running hash of the
  chain file, keyed with the node's identity. A chain file from someone else, an edited one or a restored backup is verified in full. Whoever can read and
  write the data directory can make a false one, and so make this node believe a chain without work. The same person could already take the identity,
  sign contradicting votes with it, and change the rules file and the peers. Never start a node on a whole data directory that someone else made.
- **Blocks read back from disk.** Old blocks are served from the chain file. Each one is checked against what this run stored or verified (a short checksum of the
  line, and the block hash) before it goes out, so a bad disk makes a block missing, not wrong. The checksum is against damage. Somebody who can write the file
  could meet it, but the block hash and the signatures are checked by whoever receives the block.
- **Upgrades.** A rule change applies at a height, and a node without it is on another chain from then on. Get the rules and their hash from
  someone you trust, and upgrade before that height.
- **Supervisor port** (7899 by default). It listens only on the own machine. Any local program can read the job status. Stopping it or
  starting a backup needs a key from the data directory. Whoever can write `bekci.json` can run programs as the supervisor's user.
- **Ports.** Open only `--public-port` to the internet. The main port, the gateway and the miner port are for the own machine; the main port
  offers more than the public one, so do not put a proxy in front of it. Behind a proxy, the limits of the public port see only the proxy's
  address, so the proxy must limit its own clients.

## Supply chain

- **Releases.** None has been published. There is no signing key yet, so builds stay unsigned until one exists. Build from the source in this
  repository.
- **Dependencies** are pinned by `Cargo.lock`. [`DEPENDENCIES.md`](DEPENDENCIES.md) records the review status of those it lists, today one: the
  Noise library `snow` 0.10.3. The README inside that version says it has not received any formal audit. The library's current README
  mentions one audit and does not say of which version. **We make no audit claim for `snow` or for the primitive crates at these
  versions.** The other dependencies are not listed there yet, and we make no claim about them either.
- **RandomX** is built from the source in `third_party/RandomX`. Its README lists four audits from 2019. They cover RandomX at that time, not
  later additions or the way JJ uses it.
- CI does not compare the dependencies with a list of known vulnerabilities.
- The build trusts the compilers, crates.io, GitHub and the accounts of the maintainers.
- Fuzzing, mutation tests and simulations find bugs. They do not prove that there are none. See [`docs/LONG-RUNS.md`](docs/LONG-RUNS.md).

## Accepted for now

| Risk | What would change it |
|---|---|
| No outside audit | an audit of the consensus rules, the wallet and the transport |
| A majority of the hash power is cheap | more independent miners; finality v2 |
| Few probers choose the finality members | independent probers; bonds, once coins are spread wider |
| Coins not widely spread yet | wider distribution |
| No forward secrecy for mail if the seed leaks | one-time keys published by the recipient |
| Mail tags that anyone can compute | tags that outsiders cannot link |
| Padding off by default | on by default, once all wallets can read it |
| Plain HTTP for wallets and browsers | TLS or another encrypted connection in the wallet |
| The first contact between nodes is trusted | identities pinned in advance |
| No checkpoint key and no listed network, so no signed checkpoint for new nodes | a checkpoint key, a public network, and a checkpoint with each release |
| Unsigned builds | a release key |

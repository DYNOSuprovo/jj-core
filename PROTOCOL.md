# JJ protocol

The entry point to everything that two JJ programs have to agree on.

| Where | What |
|---|---|
| [`docs/SPECIFICATION.md`](docs/SPECIFICATION.md) | **the consensus rules**, complete and readable from start to end: data types, blocks, proof of work, transactions, rewards, names, probers, finality, bonds, every key of the rules file, every parameter; then the choice between chains and the exchange of blocks |
| [`tests/vectors/spec`](tests/vectors/spec) | test vectors for it, made by the real code |
| this file: names | every fixed Turkish name with its English meaning |
| this file: the other sections | what a node does beyond the rules (which peers, what it keeps and passes on), services, the encrypted transport, reasons for the default values |

JJ started as a Turkish project. Some names are part of data that is already signed, hashed or stored on the running
chain, so they cannot change: if they did, existing signatures, addresses and proofs of work would no longer verify.
These names are listed below with their English meaning. The same tables are in [`src/wire.rs`](src/wire.rs), which is
the source; `tests/spec_documents.rs` fails if a name of it is missing here.

The sections after the names say what they are: **consensus** (then it only points to the specification), **node** (a node's own behaviour or setting) or **network** (what programs have to
agree on to talk to each other, without effect on which blocks are valid).

## How signing and hashing use them

- **Transactions.** A transaction is a JSON object. Its signature covers the compact JSON text of the object without the `imza`
  (signature) field: keys, key order and values as they are, white space and escapes normalized ([specification](docs/SPECIFICATION.md), 2.2 and 2.3). That is why the field names below cannot change.
- **Blocks.** The block hash is computed over a separate object with one-letter keys (specification, 3.3), so block field names do not enter
  the hash. They are still the storage and exchange format.
- **Names of other networks.** Binding a name from another network signs a text with that network's wallet, so the text is
  fixed too.
- **Keys.** Mailbox keys and envelope keys are derived with fixed labels.

## Record kinds

Transaction kinds (`tur`, inside signed transactions: `para`, `isim`, `isim-niyet`, `devir`, `bag`, `deneme`, `denemeler`, `uye-ol`, `uye-cik`, `takas-kilit`, `takas-al`) and service record kinds
(`t` in `hizmet.jsonl`: `site`, `kutu`, `bag`, `bag-sil`, `mail`, `mail-gone`).

| Name | Meaning |
|---|---|
| `para` | transfer |
| `isim` | name registration |
| `isim-niyet` | name commitment (commit-reveal: hash of name, salt and sender, with a locked deposit) |
| `devir` | name transfer |
| `uye-ol` | become a finality member: lock the bond (from bondHeight on) |
| `uye-cik` | leave the finality members: start unbonding (from bondHeight on) |
| `takas-kilit` | lock coins for a swap: for a recipient, under a hash, until a height and a time (from swapHeight on) |
| `takas-al` | take the coins of a lock with the secret, or give them back without it (from swapHeight on) |
| `bag` | bind a node identity to a reward address |
| `bag-sil` | remove a bind |
| `kutu` | mailbox announcement |
| `site` | site announcement |
| `deneme` | probe result (written by a prober; below `proberRecordHeight`) |
| `denemeler` | probe results of one round (written by a prober; from `proberRecordHeight` on) |

## Finality records

Consensus: the forms, the vote text and all checks are in the [specification](docs/SPECIFICATION.md), section 10.

| Name | Meaning |
|---|---|
| `oy` | finality vote record (one signed vote) |
| `kanit` | slashing evidence record (two signed votes of one member) |

Finality v2 has only been active on test networks. The earlier vote text without the chain root is not accepted anywhere, and there is no transition.

**A node and its own votes** (node). A node refuses to vote with a vote log that has an entry for another root.
`GET /votes-of?voter=<address>` returns the `oy` records a node holds for one voter, highest target first, at most 64. A node that
lost its vote log, or starts from a backup of it, reads its own votes back this way and from the blocks. It signs nothing until it
has a justified source above B + 2E, where B is the highest of: its stored blocks after the sync, the peers' tips (one whose blocks
nobody delivers counts at most 2E above the stored blocks), and the targets of its own votes found. A vote with its source at or above
another's target is neither a double nor a surrounding vote with it. This is a rule of the node, not of consensus (`src/votelog.rs`). B
is set once two peers have answered (the highest answer counts), or one after 10 minutes, with a warning in `/status`. If B + 2E is below
`finalityV2Height`, no vote can exist yet and the node votes as soon as B is set.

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

From `bondHeight` on finality members put up a bond. Consensus: `uye-ol`, `uye-cik`, slashing, the grace and the return are in the [specification](docs/SPECIFICATION.md), section 11. What follows from the rules:

- **Weight.** Every member counts as one, whatever the bond.
- **Leaving.** Members without a locked bond leave outside the change limit. If many leave at once, finality stops until the set has enough members that vote; it does not go on with
  members that have nothing at stake.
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

Consensus: scores, single results (`deneme`), compact records (`denemeler`) and the nodes a prober has given up are in the [specification](docs/SPECIFICATION.md), section 7.

There is no transition at `proberRecordHeight`: single results that wait in a queue at that point can enter no block any more. The prober gives them up and goes on with records; it does not go back to single results in the same run.

**Limits.** With the default of 5000 nodes a record has at most 12,000 bytes: 5000 numbered nodes (10,349 bytes), or about 129 new ones. A prober that starts
with more new nodes needs several blocks for its first round. The lists hold at most `proberNodesMax` entries per allowed prober.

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
| `JJ dugum listesi\|{}` | digest input of a prober's node list (specification, 7.4) |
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
| `mail2\|{}\|{}` | mail stamp |
| `zarf2\|{}\|{}` | envelope stamp |
| `teklif\|{}` | stamp of an offer (sha256 of its JSON) |
| `teklif-al\|{}` | stamp of a word about an offer (sha256 of its JSON) |

For mail and envelopes the two values are the tag and the sha256 of the whole envelope: compact JSON of its fields in the order `gecici`, `iv`, `etiket`, `icerik`, a missing one left out. So a stamp fits one envelope only.
Test vectors: `tests/vectors/spec/stamps.json`. Older programs stamped `mail|` or `zarf|`, the tag and the sha256 of `icerik` alone; such a stamp is refused (`stamp`). Records that a node has stored before stay readable there, but other nodes do not take them any more.

## Envelope plaintext (padding)

Network: between wallets. Envelopes never enter the chain.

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

Network: between wallets, through nodes.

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

Network: between a page and the node that serves it.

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

What the user agrees to is byte for byte what the wallet window showed. A request is refused unseen when that is not possible: the site has no plain name (`a-z`, `0-9`,
`.`, `-`, at most 62), a text has control characters other than a line break, marks that are not seen (such as U+200B, U+202E, U+FE0F), or is longer than 30000 bytes, a
subject has a line break or more than 400 bytes, or an amount is no plain decimal number.

Jobs a page can ask for (`jj.istek({ is: <job> })`):

| Name | Meaning |
|---|---|
| `kimlik` | identity |
| `mail-oku` | read mail |
| `mail-gonder` | send mail |
| `ode` | pay |
| `imzala` | sign |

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
| `bilinmiyor` | not known whether it was done: a payment or a mail may have gone out. Do not ask again without the user looking first |
| `anahtar` | bad wallet key |

## Data-directory files

Node.

| Name | Meaning |
|---|---|
| `zincir.jsonl` | chain: one block per line, in the order they were accepted, side branches included. A running node reads old blocks from it (`src/blocks.rs`), so it must not be edited or replaced while the node runs |
| `zincir.jsonl.left-<height>` | the blocks, from that height on, of a branch the node gave up because it does not contain the entry checkpoint |
| `join.json` | the entry checkpoint, the decision to start without one, node options kept by `jjnet setup`, and the branch given up for the checkpoint (`{ checkpoint: { height, hash }, fromGenesis, node: { port, peers, mine, network, block-time }, left }`) |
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

Node.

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

These names are used in transaction and block bodies, data files, the keystore, messages between nodes and the HTTP API. Some have different meanings in different objects:

| Name | In a block | In a transaction | Elsewhere |
|---|---|---|---|
| `is` | required work | work kind of a `deneme` | a job of the wallet gateway |
| `odul` | | reward address of a `bag` | an amount |
| `isim` | | a kind, the field with the name, and a work kind | a name |
| `bag` | | a kind | the binding of a name of another network |
| `oy` | | | a kind of finality record and the field with its vote text |
| `t` | | | a time; in `hizmet.jsonl` the kind of the record |
| `ozet` | | commitment hash | a block hash or file hash |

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
| `denetlenmedi` | unchecked |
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
| `kazdigi` | mined count |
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

`rules.json` uses English keys. Every key with its type, unit, default and effect, and the combinations that are refused: [specification](docs/SPECIFICATION.md), section 9. A data directory from before the rename has `kural.json`. The node converts it once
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
(`RULES MISSING`). `--network` alone is not enough: it fixes the network root, not the rules. A `rules.json` with a malformed value does not start (`RULES INVALID`, with the key and what it needs), nor do the rules of a named network without `timedHeight`, `strictBlockHeight` and `feeHeight` 1. A data directory that has a chain but no
`rules.json` does not start either, whatever a peer serves, unless `--rules-hash` is given.

**Canonical form and hash.** The canonical form is the rules object as compact JSON (specification, 2.2): no spaces, keys in the order the file carries them, non-ASCII characters as UTF-8, integers in plain decimal. It is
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

**The legacy network is the weaker mode.** There is no public network. A private chain run by the author exists and has only ever
run on private machines. Its coins and those of the test network are test coins without value. A main network, if there is one, starts
from its own first block, announced beforehand, and nothing of the earlier chains is carried over to it. The private chain is from before named networks and has neither `network` nor `p2pEncryption` in its rules. It works as before: its nodes run in `prefer`, a new one may join with `--peers` alone and then
takes rules of that shape from a peer over plain HTTP, unchecked. Between two legacy nodes only keys with a height of
their own are compared, as above (a warning before the height, dropped from it on); a difference in any other key goes unnoticed, and a node without rules yet is not judged. Someone on the path can give such a joining node other legacy-shaped rules. `--rules-hash` or a rules file closes this
there too. A node given `--network` never takes this path.

### Known networks and the entry checkpoint

Node behaviour, not a block validity rule (`src/join.rs`, `src/pin.rs`). The rules hash of no network changes.

**The list** (`assets/networks.json`) is part of the program: `name`, `label`, `state`, `rulesHash`, `seeds`, `checkpoint`, `test`, `startWithoutCheckpoint`. No option, environment variable
or file adds to it. No network in it is open today; `jj-fable-test-1` stands in it as planned, without a seed. `--join <name>` uses the entry's rules hash as `--rules-hash` and asks its seeds for the rules after the `--peers`.
A network is recognised by its rules hash, however the node got the rules; its seeds are then added to those of the rules.

`test: true` marks a test network whose coins have no value. The setup says so, and the node says so in its log and in `/status` (`testNetwork`), always. Only such an
entry may also have `startWithoutCheckpoint: true`: its first start then needs neither a checkpoint nor `--trust-peers-from-genesis`, and the setup shows one line instead
of asking. A list with `startWithoutCheckpoint` on any other entry is refused, and the program with it does not start. As soon as the entry has a `checkpoint`,
`startWithoutCheckpoint` is ignored, also if that checkpoint turns out not to be valid.

**A checkpoint file** is the signed text, six lines ending in `\n`, and directly after it the SSH signature block of `ssh-keygen -Y sign` (SSHSIG
version 1, `ssh-ed25519`, SHA-512 or SHA-256, namespace `jj-checkpoint`). `block` is a final block of the network, `height` its height, `date` the UTC day of
the signature. The text has one spelling only. It is accepted from the checkpoint keys built into the program (`CHECKPOINT_KEYS`). Release keys (`RELEASE_KEYS`) are a
list of their own: a signature of one of them counts only if the key stands in both. Both lists are empty, so no checkpoint is accepted yet.

**First start.** With no chain in the data directory and the rules of a listed network, the node starts only with a valid checkpoint (from the list
or `--checkpoint-file`, or the one in `join.json`), with `--trust-peers-from-genesis`, or if the entry says `startWithoutCheckpoint`. Rules that name a listed network but have another hash are refused.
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
  own slots (`--max-incoming`, 16) and never fill or block an outgoing slot. One whose address the node also learns in a way named above
  becomes an outgoing peer, under the same limits.
- **Anchors.** `anchors.json` in the data directory holds the 2 outgoing peers that answered most recently; on restart they
  are tried first.
- **Seeds.** The rules key `seeds` (an array of `http://host:port`), the network's entry in the list built into the program
  (`assets/networks.json`, `seeds`) and the `--seeds a,b` option. Each can name several. Seeds are tried whenever the node has fewer
  outgoing peers than the minimum.
- **Known peers.** `known-peers.json` in the data directory: outgoing peers that answered under the same rules, at most 256 and 4 of
  one network group, forgotten after 30 days of silence. When it is full, only an address that was silent for 3 days makes room. They
  are tried like seeds, 5 in a round and each again after 10 rounds (5 min), so a network goes on and nodes find each other again when
  no seed is left. Addresses that only announced themselves are never written there. This helps only nodes that can be reached: two
  nodes behind home routers know no address of each other, and one of them has to be opened, or named with `--peers`.
- A found peer that has not answered for 10 min (`--peer-drop <s>`) is dropped.
- **Names.** A peer given by a name is looked up once: its group comes from that address, it is asked there, and as long as it is a peer
  it is reached there only (`--peers` entries are looked up again, at most once a minute). When it has not answered for 2 minutes its name is
  looked up again (2 seconds at most); if the address is another one and the old one does not answer, the peer is judged anew there. Without an address a name is no outgoing peer; a name whose answer comes late is tried again in the next rounds.
- **Warnings.** `/status` has `peerWarnings` (absent when empty), and the log has `PEER WARNING`, when no new block has arrived
  for `--stall-warn <s>` (default: 30 block times, at least 10 min), or when 2 or more outgoing peers are all in one group.
- **Finals claimed by peers** (`src/final_claims.rs`; only with finality v2 active at the tip). `/tip` then also has `final`:
  `{ height, hash }`, the node's highest final. A peer whose claim conflicts with this node's highest final, or stays above it while this
  node's final has not moved for 5 block times (at least 2 min), is named in `peerWarnings`, in the log (at most once an hour per
  peer and kind) and in `/status` `finalityV2.unverifiedFinals` (`peer`, `identity`, `height`, `hash`, `kind`, `since`). A claim is not
  proof: it never halts the node or changes its tip or votes.
- `--discovery 0` (tests) keeps the old behaviour: exactly `--peers`, no anchors, no known peers, no seeds, no announcements.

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

## Fetching missing blocks

Node behaviour; no consensus effect. A node asks its peers for their tips, one every 2.5 seconds. A peer that names a block and twice in a row does not give it, or gives a bad one, is not asked for blocks for 60 seconds, then for 120 each time (never longer than a quarter of `--peer-drop`), unless no other peer has given it a good block on request within the last 3 minutes; its tip is still asked for. A good block ends this, a tip does not. One that twice in a row does not name a tip is not asked at all for 60 seconds, unless all peers are like that. The whole question has 6 seconds. A tip that took more than 3 counts, but twice in a row leads to the same pause, unless that peer is the only one that gave a good block within the last 3 minutes. While all peers are slow or silent, each has 15 seconds. If the node does not know a tip, it goes back from there block by block until one follows on a block it has, and then takes them all in order. After 10 single blocks it asks for whole runs (`GET /blocks/<hash>`, at most 500 blocks and about 4 MB
in one answer), or goes on with single blocks if the peer has no runs, and repeats a request without an answer up to 4 times. The log says that it is behind and fetching. For blocks that somebody pushed to the public port it stays with single blocks and 10 minutes.

A node may be off for any time in this way, as long as its last block is on the others' chain. Only if its own chain parted from theirs more than `stateDepth` (300) blocks below its tip, or below its last final, does it not follow block by block; see "Deep resync" for that.

## Handing over missing blocks

Node behaviour; no consensus effect. A node that gets a block without knowing the one before it answers `unknown-parent` and fetches the gap from the sender. It cannot do that if the sender cannot be reached from outside, such as a miner at home behind a router. So the sender hands the gap over itself (`src/node/handover.rs`):

1. It waits 5 seconds, in which the peer may fetch the blocks itself. Then it asks for the peer's newest block (`GET /tip`).
2. If it does not know that block, it has to fetch, not give, and does nothing. Otherwise it takes its own blocks after the last common one. If the peer would have to go back more than `stateDepth` (300) blocks for that, it does nothing: no peer does.
3. It sends them, the oldest first, with `POST /block`. To `busy` it waits a second, 30 times at most. Without an answer it sends the block again after a second, 4 times at most; if it had arrived, the answer is `exists`, and it goes on. Any other refusal ends it. After 300 blocks it pauses for a minute and goes on until the peer has everything, however long the gap is.
4. Before each block it looks whether the peer is still in its peer list, the same one that gets every new block. If not, it stops at once.

It does the same for a peer whose newest block is an older one of its own and has not changed for 30 seconds. That is seen in the round that asks the peers for `/tip` anyway, and it helps when the answer to the block was lost too, or when no further block comes.

If a peer stands for 3 minutes although it lacks at least 3 blocks, handing over has not helped. The log and `peerWarnings` in `/status` then say `my blocks do not arrive at <peer> ...`, and `NO PEER TAKES MY BLOCKS ...` if that is so for every peer.

The other side says so too, whatever version the sender runs: if blocks that follow on none of its own keep arriving for 3 minutes, `peerWarnings` has `blocks arrive that follow on none here ...`. The height in it is what the block says; nobody can check it before the blocks in between are there.

When it has ended, it begins again for the same peer after a minute at the earliest. The peer needs nothing new for it, so it also works with older versions on the other side.

## Balance of one address

Network: the HTTP API.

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

## Locks of swaps

Network: the HTTP API, on the main and the public port. Everything in the answers is in the blocks already.

`GET /swap/<id>` (64 lower-case hex digits; anything else gets 400 `{ "hata": "id" }`): `height` and `time` of the node's tip; `lock`, null if no lock with this id is open there, otherwise `id`, `from`, `to`, `amount`, `hash`, `height`, `time` (its end) and `returns`
(specification, 5.6); `final`: whether the lock was open in the last final state, the one of `/confirmed`; `finalHeight`, its height. A waiting transaction is no lock.

`GET /swaps/<address>` (88 hex digits): `height`, `time` and `locks`, the open locks from or for this address, at most 200.

## Agreeing on a swap

Two people who do not trust each other give each other two texts. They can go through any channel: both are signed, and neither holds a secret. `src/deal.rs` has the texts and all checks. The wallet begins a swap, and posts or takes an offer, only on a network with a name.

1. The buyer of the JJ: `jj-takas-istek.<JSON in base64url>.<signature>`, with the network, the amounts, the coin, the buyer's two addresses and until when the offer holds. The signature (by the buyer's JJ address) covers `jj-takas-istek|{}` with the sha256 of the JSON.
2. The seller locks the JJ for 24 hours and at least 720 blocks, and answers `jj-takas-soz.<JSON>.<signature>`: the request, the seller's two addresses, the id of the lock and its hash. The text signed is `jj-takas-soz|{}` with the sha256 of the JSON.
3. The buyer locks the other coin for 2 hours. 4. The seller takes it, which shows the secret. 5. The buyer takes the JJ.

**The buyer's program pays only if** the answer holds the buyer's own request unchanged; its own node is on that network and has a block of the last hour; the lock is there, from this seller, for this buyer, with exactly this amount and hash; it is final; and it ends at least 600 blocks
from now and 20 hours after the buyer's own lock would, with the clock slack of both chains taken off; and the request ended at most 2 hours ago. A request that was not used by then is closed 10 minutes later, and the program never pays for a closed one.

**The seller's program shows the secret only if** the other lock is on the agreed chain, opens completely with one SHA-256 of the secret, has this hash, is for the seller's address, holds at least the agreed amount, is final, and leaves 30 minutes and the clock slack of that chain.

**What if one computer is off?** Both programs have to be on at their turn, and nothing is lost by being off before it:

| Who is off | What happens |
|---|---|
| The seller, for the whole two hours in which the other coins are locked; or the program runs, but nobody gives it the password | Nothing has been shown, so nothing can be taken. The buyer gets the other coins back after two hours, the seller the JJ after a day |
| The seller, right after showing the secret | The claim is on its way and needs nobody. Only if it fails or is lost, **and** the program does not come back before the two hours are over, the buyer can take the JJ and get the other coins back as well. So leave it on until it says that the swap is complete |
| The buyer, after paying | There are at least 20 hours to come back and take the JJ. After that the JJ return to the seller, who has the other coins too |
| The buyer, after the two hours, if the seller did nothing | The coins wait in the lock until the buyer's program takes them back |

**The seller's secret** is in no file. It is exactly 32 bytes: the first half of HMAC-SHA512 over `<JJ network's name>|<id of the request>|<random number of the offer>`. The key is the first half of HMAC-SHA512 over the label `jj takas sirri`, which nothing else uses, with the wallet's seed as key. The random number has 32 bytes and comes from the
system's generator for every offer anew. Only the random number is kept, so whoever reads the disk needs the keystore's password or the 24 words as well.
A running program keeps the key in memory. After a restart it asks for the password once; before that it says which swaps wait and until when. Without the password nothing is lost by itself: the other coins go back to the buyer after two hours, the JJ return after a day. There is no option to keep the secret
open on the disk for a program without a user: it could not sign the claim without the password either, so such a program has to be given the password by whatever starts it.

If somebody learns the secret **before** the other coins are locked all the same, the buyer can take the JJ for nothing, and no program can prevent that. If it is learned **after** that, the seller still gets the coins as long as the program runs: it sees that the JJ are gone and takes the coins at once.

There is no option to go on in spite of a refusal. One exception is built in: against a coin of a test network the JJ lock need not be final, because such coins have no value, and a test network may have no finals.

**The coin is bound to its network.** `NIM` belongs to the network that Nimiq's nodes call `MainAlbatross` (number 24), `NIM-test` to `TestAlbatross` (number 5). `XRP` belongs to the network with `network_id` 0, `XRP-test` to the one with 1. The program asks every node which network it runs; on Nimiq it also reads the number from the signed bytes of the transaction that made the lock. If one of
them does not fit the coin of the deal, the deal is refused. So real coins cannot be called test coins to get around the wait for a final. Every later chain needs the same.

**Nimiq** (`src/nimiq.rs`). The lock is an account of their protocol (HTLC); there is no contract. The program reads its terms from the bytes of the creating transaction, whose hash it computes itself. It has to believe a node only that the transaction is in the chain and final, so for real coins three nodes
must agree ("Locked swaps", third condition; whether they are independent the program cannot see). Final: the block lies in an earlier batch than the newest one. Whatever several named nodes say counts only if all of them say it, with one exception: a shown secret is taken from any of them, because it proves itself by its hash and a
node could hide it. **A node answers a transaction with its hash also when the transaction is invalid**, as if it had taken it (seen on their test network). So the program looks for everything in the chain and sends again until it is there. The seller's program also refuses another kind of hash than SHA-256 and more than one round. The claim shows the secret, also if it fails; a claim can carry 32 or 64 bytes, and the buyer's program finds both.

**A list is read to its end.** Anybody can put hundreds of worthless transactions on an address, on Nimiq for nothing, and nodes give out a list in pages. A seller could bury the claim, and the secret in it, while the buyer is away. So the program asks for page after page, not for a fixed number of them:

- **Nimiq: the list of the lock's own address**, to its end. It holds the lock, the claim or the refund, and what others send there in vain.
- **XRP Ledger: a lock has no address.** The claim stands in the list of the sender, a failed one in that of the recipient. The program reads both from the ledger of the lock on, the oldest first, and stops at the claim. So junk helps only before the claim, within the two hours of the lock, and each transaction costs a fee.

What reading costs: one request for 500 transactions (Nimiq) or 200 (XRP), from every named node. The limit is a time, ten minutes for one list. A list that has not ended by then counts as no answer, never as an empty one: the program says so and tries again, and any other named node can still show the secret.

**Once the secret is out, nothing may hold up the claim.** Until then the program needs an answer from every named node. Afterwards it needs none in particular: it signs the claim for every height, amount and sequence number that any node names (only the right one can enter the chain), and sends it to all of them. It does
so also if the own JJ node is off.

**XRP Ledger** (`src/xrp.rs`). The lock is the built-in escrow with a PREIMAGE-SHA-256 condition and `CancelAfter`; there is no contract. The program reads its terms from the bytes of the creating transaction, whose hash it computes itself; a transaction with a field that it does not know is not read. A validated ledger is final.
The seller's program refuses a lock with another condition than the one for exactly 32 bytes, without an end, with `FinishAfter`, or with a destination tag. Other than on Nimiq:

- **A transaction does not say for which network it is.** One that was signed for the test network would be valid on the main network if the same key had coins there. So the wallet has another key for each network (path `m/44'/144'/<account>'/<network_id>'`). The path is our own, so the coins at such an address are reached with
  this program only.
- An address exists only with a reserve on it (1 XRP on 17.12.2026), and an open lock keeps a further 0.2 XRP back. The program asks for both before anything is locked: the seller's address has to exist before the JJ are locked.
- A claim costs a fee of about 350 units of 0.000001 XRP, because of the condition; the program offers 5000.
- Anybody can send the claim once the secret is known. The coins go to the recipient in any case.

**A further chain** is one module that implements `Other` (`src/other.rs`), an entry in `deal::COUNTERPARTS` and a row in the table of "Locked swaps". The steps, the refusals, the texts and the files are the same for all.

## Offers

Node behaviour, no consensus effect. "I sell 5 JJ for 70 NIM-test": nodes pass offers on and keep them in memory (`src/offers.rs`). Nothing of it enters the chain, and an offer binds nobody. Only on a network with `swapHeight`, and only against coins of test networks; a node refuses others (`coin`) until the
conditions in "Locked swaps" are met.

`POST /offer`, on the main and the public port: `offer`, `signature`, `stamp`. `offer` has exactly these fields, in this order; with any other the answer is `invalid`:

| Field | Meaning |
|---|---|
| `network` | the JJ network's name, `""` without one |
| `maker` | JJ address of whoever makes the offer, 88 hex digits |
| `slot` | 0 to 9: the place among the maker's offers. A later offer in the same place takes the place of the earlier one |
| `sells` | true: gives JJ for the coin; false: wants JJ for it |
| `jj`, `least` | amount and smallest part, in units; `least` at least 1 JJ. Both 0, and `other` too: cancels what is in that place |
| `coin`, `other` | the other coin, and how much of it for all of the JJ, in its smallest units. A part costs its share, rounded in favour of the maker |
| `made`, `until` | ms; at most 24 hours apart |

- **Signature**: by `maker` over `jj-teklif|{}` with the sha256 of the JSON. **Stamp**: at least 22 bits over `teklif|{}` with the same sha256 (as in "Work-stamp inputs"), so it covers the whole offer.
- **Also refused**: `old-version` (a later one is known), `expired`, `time` (made more than 10 minutes in the future), `network`, and `balance`: the offers to sell of one address together may not exceed its balance at the tip. Whether somebody who wants to buy has the other coin, no node can see; wallets say so.
- **Room**: 2000 offers to sell and 1000 others. When it is full, the one with the least work leaves if the new one has more; otherwise `full`. Who has a place already can always change or cancel.
- `GET /offers`: `time` and `offers`, the best price first, without cancellations and without offers of JJ that have been spent. `GET /offers-all` (with cancellations) and `GET /offers-trace` (equal if two nodes hold the same) are for nodes: one that was off asks its peers.

A node can leave offers out, or keep showing one that was cancelled; it cannot invent or change one. A wallet checks signature, stamp and end itself. A price on the board is not a market price: anybody can post any offer, also to themselves.

## Taking an offer

Node behaviour, no consensus effect. The texts of "Agreeing on a swap" travel through the nodes instead of by hand (`src/takes.rs`), in memory only and for minutes. Anybody can read them, as anybody can read the swap on the two chains later. In both directions the JJ are locked first, and for longer:

| The offer | 1. The taker | 2. The maker | 3. The taker |
|---|---|---|---|
| sells JJ | sends its request (`jj-takas-istek`) | locks the JJ, sends the answer (`jj-takas-soz`) | pays (on the other chain) |
| buys JJ | says that it sells | sends its request | locks the JJ, sends the answer; the maker pays |

`POST /take`, on the main and the public port: `offer`, as it stands on the board, with signature and stamp; and `words`, one to three of them, each with `word`, `signature` and `stamp`. It is always sent as a whole. A `word` has exactly these fields, in this order:

| Field | Meaning |
|---|---|
| `network` | the JJ network's name, `""` without one |
| `offer` | sha256 of the offer's JSON: its maker, place, time, amounts and price |
| `maker`, `taker` | the two JJ addresses, 88 hex digits |
| `jj` | how much of the offer |
| `step`, `before` | 0, 1, 2; and the sha256 of the word before, `""` in the first |
| `text` | the request, the answer, or `""` if a taker only says that it sells; at most 2000 characters |
| `proof` | with a request: public key and signature (hex, a point between them) of the paying address over `jj-takas-odeyen\|{}` with the sha256 of the request's JSON; otherwise `""` |
| `made`, `until` | ms; at most 20 minutes apart. `made` at most 1 minute ahead of the node's clock |

- **Signature**: over `jj-teklif-al|{}` with the sha256 of the word's JSON, by the taker for the steps 0 and 2, by the maker for step 1. **Stamp**: 22 bits over `teklif-al|{}`, as for an offer.
- **Bound to one offer.** A take enters a node only while exactly this offer stands there (`offer`). A later offer in its place, another price or a cancellation ends it at once, unless the maker has answered it already.
- **Only what follows from the offer.** Network, buyer, amount, coin, price and end in a request are compared with the offer and the word, those in an answer with the request; anything else is refused (`text`), by nodes and by wallets. So is a request without the proof that the address it pays from is the buyer's own (`proof`). The hash and the times of the lock are not taken from the answer: the buyer's program reads the lock on
  the chain and compares ("Agreeing on a swap").
- **Declining.** `POST /take` with `decline`, the sha256 of the take's first word, and `signature`, the maker's over `jj-teklif-ret|{}` with it. Only for a take that the node holds (`unknown`) and that is not answered (`answered`). All that this address has said to this offer goes, its places are free
  at once, and it is refused (`declined`) until the offer changes. A node remembers 10,000 of them, the oldest goes first.
- **Room**: 2000 takes, 20 of one offer, 5 by one address. The first 2 of each offer have a place also when the 2000 are full, up to 8000 in all. Then new ones are refused (`full`); nobody's take is pushed out by another. Whoever wants to sell to a buyer needs the JJ for all of his takes (`balance`). Also refused: `expired`, `time`, `network`, `coin`, `other-answer` (a second answer to the same word).
- `GET /takes/<address>` (88 hex digits): `time`, `takes`, those that this address has made or received, and `declined`, those of them that were declined not long ago. `GET /takes-all` and `GET /takes-trace` are for nodes, as with offers.

**The wallet** checks everything again and believes no node. It asks at every step that commits its owner, with the full terms and a number that has to be typed with the yes. So a take that appears while somebody is typing cannot get that yes. It writes down when its own offers were made and how much of them is agreed: a node that still shows an old
one gets nothing for the old price, and nothing is sold twice. After a yes it posts what is left of the offer, or takes it off the board.

While it watches, the maker's wallet declines by itself whoever takes an offer to sell and has not enough at the address they pay from, or names an address that another open swap or take of this maker counts on. It looks again every minute. Other takes the maker declines with `no` and the number.

**What this does not prevent.** Holding places costs work and, against a maker who watches, coins at an address for each place; new addresses cost nothing. The offer of a maker who does not watch can be filled for twenty minutes at a time. Then people agree by hand, as before. A taker may also never pay: the JJ of the maker are then locked for a
day. That the coins are there when the maker says yes does not mean that they still are later.

## Swaps for a program

Between a program with a window and the wallet on the same computer (`src/wallet_cli/room.rs`); nothing of it goes over a network. The wallet runs as a child process with `JJ_INPUT=json`. The first line on its input is the record with command, options and password. Everything on its output is one JSON object in each line; an error that ends it goes to
the error output, which is for a log and not to be shown: it can quote a server. On the output itself there are only the fields named here, with numbers, addresses, hashes and fixed names; no sentence, and nothing that another side has worded.

Without a password, the record is all that goes in:

- `offers --data 1`: `{"type":"offers","offers":[...]}`, each with `id`, `maker`, `slot`, `sellsJJ`, `jj`, `least`, `other`, `until`.
- `swaps --data 1`: `{"type":"open","swaps":[...]}`. `state` is `locked` if the swap needs the program and the password soon, otherwise `asked`.

An amount is `coin`, `units` (whole number of the smallest unit), `places` and `text`.

`swap-room` stays on until its input is closed, takes every open swap further as `swaps --watch 1` does, and says `{"type":"state",...}` whenever something has changed:

| Field | Meaning |
|---|---|
| `swaps` | what is open: `id`, `buysJJ`, `jj`, `other`, `state`, `until` (when the present lock or request ends), `onAgain`; `claimFee` only if taking the JJ costs more than the terms said, because the network asks for more since |
| `ended` | the same for what has ended since the start |
| `questions` | the terms that wait for a yes |
| `offers` | the own offers on the board |
| `trouble` | `null`, or why this round is not complete: `node` (the own JJ node does not answer), `round` (something else); the next one tries again |

`onAgain` is `null` if nothing of one's own is locked. Otherwise it says until when the program has to be on again if it is closed now: at the time `by`, or `withinMs` after closing. `elseLost`: `true` if coins can be lost after that, `false` if only the swap does not happen and one's own coins return. It is in `swaps --data 1` too, and comes from the wallet's own file, so no
silent node can hide it.

States of a request: `waiting-for-answer`, `asked`, `asked-late`, `declined`, `lock-awaited`, `answered`, `answer-refused`, `answer-unseen`. Of a swap: `locking-jj`, `jj-locked`, `other-lock-wrong`, `taking-coins`, `coins-arriving`, `locking-coins`, `coins-locked`, `coins-taken`, `coins-returning`, `taking-jj`, `jj-unseen`, `leaked`, `trouble`. At
the end: `complete`, `returned`, `not-sent`, `over`, `coins-gone`, `jj-missed`, `jj-gone`, `leaked-lost`.

Lines to it, each with a number `nr` of one's choice; it answers each with `{"type":"answer","to":<nr>,"ok":...}`:

| Line | Effect |
|---|---|
| `{"do":"take","offer":"<id>","jj":"3"}` | says `{"type":"terms","terms":{...}}` for this part of the offer. Tells nobody and locks nothing |
| `{"do":"yes","terms":"<hash>","amount":"42"}` | does the step of these terms |
| `{"do":"no","terms":"<hash>"}` | declines it, if `mayDecline` |
| `{"do":"leave"}` | forgets the last `take` |

**Terms** have `step` (`take-offer`, `ask-seller`, `lock-jj`, `lock-coins`), `give`, `get`, `with`, `until`, what else belongs to the step (such as `coinsThere`: whether the buyer's coins are there now, or `null` if that cannot be seen; and how long each side is locked; for `lock-jj` also `fee`, the network fee that locking costs: exactly this one is paid, and if the network asks for another one the answer is `changed`; for `lock-coins` `claimFeeUpTo`, the most that taking the JJ normally costs later, and `claimFeeAtMost`, half of the JJ: if the network's fee has risen since, the claim pays more than the first, never more than the second, and says so; for both `otherFeeEach`, the most that one transaction on the other chain costs, or `null` if it costs nothing there), and `terms`, the sha256 of the JSON before this field was added. The program shows them and has the
amount under `give` typed again. At the yes the wallet makes the terms anew: only if their hash is the one in the line, and the amount is the same, does it go on, with the same checks as in a terminal. `lock-jj` and `lock-coins` lock something, the others do not.

Refused: `changed` (these terms do not stand any more), `amount`, `input` (no such line), `not-ready` (the other chain does not answer, or this address has not what it takes there), `failed` (the step was refused; `swaps` says what is open).

No password, key, secret, words or file name is in anything that goes out.

These lines are all that `swap-room` does: it sends no payment, registers no name and posts no offer. It keeps the keys while it is on, because a swap goes on by itself, but not the password. When its input closes, also because the program that opened it was killed, it ends within a few seconds, whatever it waits for. A step that is cut off goes on at the next start.

## Web pages and the main port

Node.

The main port is bound to 127.0.0.1, but a page in a browser on the same computer can send requests to it. The node therefore:

- refuses (403) every `POST` that carries an `Origin` or `Referer` header, whatever the path. Programs, peers and the wallet send neither. The
  one exception is `/bind` from the node's own bridge page (`/bridge`): both headers must name the host the request was sent to;
- sends no `access-control-allow-origin` with `/status`, `/confirmed` and `/balance/<address>`, so a page of another origin
  cannot read them. `/balance` is among them for every address: a rule for the operator's own address alone would tell a page which one that is;
- refuses (403) these reads, and the `/bind` exception, when the `Host` header is a name that could be someone else's, pointed at this
  computer (DNS rebinding). Accepted: an IP address, `localhost`, `<name>.localhost`, the name in `--address`, or no `Host` at all.

`POST /wallet-requests` with `{ "anahtar": <gateway key> }` lists the open requests of sites, and `POST /wallet-result` answers one. The key is never part of an
address.

`POST /mine` starts or stops the node's own mining: `{ "anahtar": <gateway key>, "on": true|false, "reward": <address, optional>, "threads": <1 to the
number of cores, optional>, "onlyIdle": true|false (optional) }`. The key is the one of the wallet gateway (`kapi-anahtari.txt` in the data directory, new at
every start). With `onlyIdle` the node does not mine until mouse and keyboard have rested for a minute; a system that does not tell (all but Windows today)
answers `idle-unknown`. Without `on`, one of these two must be there, and mining stays as it is. The answer is that of `/live` with `miner`: `on`, `threads`, `cores`, `onlyIdle`, `waiting` (somebody is at the computer) and `speed`
(attempts per second). The choices are kept in `join.json` for the next start. `POST /miner` with the same key answers `miner` alone; it is not in `/status`, which would tell
everyone whether somebody is at the computer. `POST /stop` with the same key ends the node (`jjnet stop --data <dir>`).
None of these paths exists on the public port. `/status` has `mining`.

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

**How large a pushed block may be** (node). A node reads a `POST /block` of at most `blockMaxBytes` + 4,096 bytes: the largest value in force at or after `blockLimitHeight`, but at least 262,144 bytes (256 KB) and at most
9,437,184 (9 MB). Without `blockLimitHeight` it is 256 KB. It refuses a larger one (`too-large`) and fetches the block when it sees the peer's new tip, so such a block spreads more slowly. The log says so at most once in
10 minutes: `BLOCK TOO LARGE TO BE PUSHED`, with the size and the number of further ones. Older programs stop at 256 KB whatever the rules say.

Consensus: [specification](docs/SPECIFICATION.md), 2.2 (compact form), 3.4 (what is measured) and 3.5 (strict form).

From `strictBlockHeight` on, a block contains only the fields the block hash covers (plus, inside `txler`, transaction
bodies, which their signatures cover). The measured bytes are therefore all hashed or signed content: a copy inflated with
extra fields is rejected by the strict form before its size matters.

## Timestamp games and the node clock

The time rules are in the [specification](docs/SPECIFICATION.md), 4.2 and 4.4. This section records what they allow (measured by `tests/time_games.rs`, a model of 3000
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

How a schedule is read and which ones are refused: [specification](docs/SPECIFICATION.md), section 9. Where each value is used: section 12 there. The tables here say why the defaults are what they are.

- A value applies to blocks at heights at or above its entry. Earlier blocks are always checked with the value of their own height.
- A rules file with a malformed entry, a duplicate height, an unknown name, a non-integer, or a value outside the allowed range is refused at start (`rules invalid`). The node does not run with it.
- Values are always integers. Ratios are in basis points (1/100 of a percent).

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `blockMaxTxs` | 1000 | txs per block | 1 to 100000 | `blockLimitHeight` | 5x the largest block seen on the private chain (200 txs), small enough that a block verifies in well under a second. |
| `blockMaxBytes` | 1000000 | bytes of compact block JSON | 10000 to 100000000 | `blockLimitHeight` | 12x the largest block seen (78602 bytes), and the size a slow link still relays within one block interval. |
| `nameCommitMinAge` | 3 | blocks | 1 to 10000 | `nameCommitHeight` | A reveal needs its commitment this deep, so a name seen in the queue cannot be answered with a fresh commitment in the next blocks. |
| `nameCommitMaxAge` | 1440 | blocks | 2 to 1000000 | `nameCommitHeight` | About one day: an unrevealed commitment's deposit burns after this, so keeping a standing ambush costs a deposit per day. |
| `nameDepositBps` | 1000 | basis points of the name price | 0 to 10000 | `nameCommitHeight` | 10%: a day of ambush costs a tenth of the price (about 36 times the price per year); more would reveal the price class, less would make ambushes cheap. |
| `nameCommitsPerSender` | 20 | open commitments | 1 to 1000 | `nameCommitHeight` | Bounds cheap commitment piling by one sender. |
| `nameGraceBlocks` | 10080 | blocks | 0 to 1000000 | `nameCommitHeight` (names expiring at or after it) | About a week after expiry in which the name still resolves and only its owner can renew it. |
| `proberNodesMax` | 5000 | nodes in the list of one prober | 1 to 20000 | `proberRecordHeight` | Far above what the payout list of a block has room for; it bounds the state, and with it the size of a record (2 bytes per node and 2000 more). |
| `proberNodeIdle` | 10080 | blocks | 1 to 1000000 | `proberRecordHeight` | About a week without a result of a prober, after which that prober's scores for the node are deleted. In normal operation this is the limit that decides: a week is 672 rounds at 900 s, 2016 at 300 s. |
| `proberNodeIdleRounds` | 50 | records of the prober | 2 to 100000 | `proberRecordHeight` | The time must have passed in the prober's own work too. It decides after a silence: a prober that returns after weeks needs 50 records (12.5 hours at 900 s, 4 at 300 s) before anything goes. More than the 39 records that a first round with a full list of new nodes takes (5000 nodes, about 129 in a record). Not 1, or the first record after a silence would delete. |

The schedule must keep every `nameGraceBlocks` above every `nameCommitMaxAge` (the default and every entry). Whether a name was free at a commitment's height is answered from the current record alone (its registration height and the end of the previous ownership). That is correct only if a reveal window can never contain a whole earlier ownership. For example, a `nameCommitMaxAge` of 1,000,000 from some height on, together with a grace of 10,080 blocks for an earlier ownership, would allow that: a registration lasts at least 525,600 blocks and its grace, which is less than a window of 1,000,000 blocks, so the answer could be wrong. Such a schedule is refused at start.

Finality v2 (rules key `finalityV2Height`, H). Start checkpoint, epochs and member sets: specification, section 10.

A node warns in its log and in `/status` `finalityV2.startWarning` (from the moment the start checkpoint is loaded) when the state of that block has fewer than
`finalityMinMembers` members, with the number, and always when H is 1.

Who goes first when the change limit applies follows from a hash of the snapshot block and the address, so nobody knows it before that block exists. Only the miner of the
snapshot block can influence it, by discarding blocks it has found, at a full proof of work each.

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

**Conflicting finals** (`finality::resolve_conflicts`; node). Which branch a node refuses or ignores, and when it halts: [specification](docs/SPECIFICATION.md), section 14.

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

Bonded membership (rules key `bondHeight`): specification, section 11.

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `bondAmount` | 1000000000 | units (10 JJ) | 1 to 100000000000000 | `bondHeight` | A test-network amount: enough to lose, small enough for every tester. The private chain sets no `bondHeight`. A bond keeps the amount it was locked with when the parameter changes. |
| `bondUnbondBlocks` | 2880 | blocks | 8 to 100000000 (at least 4E with the key) | `bondHeight` | 4E: membership lasts up to 2E - 2 blocks after `uye-cik`, then W = 2E remains for evidence. Fixed for a bond when its unbonding starts. |
| `bondSlashBps` | 5000 | basis points of the bond | 1 to 10000 | `bondHeight` | Half: a double vote by mistake (a restored backup) hurts but does not ruin, and it still deters. |
| `bondSlashRewardBps` | 500 | basis points of the slashed part | 0 to 5000 | `bondHeight` | 5%: a reason to include evidence. At most half, so a member that mines the evidence against itself still loses. |
| `bondGraceEpochs` | 2 | epochs | 0 to 1000 | `bondHeight` | Time to bond before the bond is required. |
| `bondGraceMax` | 8 | epochs | 0 to 1000 | `bondHeight` | A hard end: with too few bonds finality stops instead of resting on scores for ever. |

### Locked swaps

Rules key `swapHeight`: specification, 5.6. **Before coins of value are locked, three things have to be true:**

1. Finality v2 is in force with independent members (specification, 5.6).
2. Several independent miners make blocks (the same).
3. **The seller's program does not have to believe somebody else's node of the other chain.** A lying node can show a lock that does not exist. The program would claim it and so show the secret, and the buyer would take the JJ for nothing. So it needs either the user's own node or a light client that checks the
   proofs of that chain; or at least three nodes of independent operators that all show the lock, all show it final, and whose bytes the program checks itself. Agreement, never the sum of what they say. The programs of today use one public node, which is enough for test coins only.

The wallet refuses coins of value until then, whatever is typed (`tests/swap_gate.rs`).

| Name | Default | Unit | Range | Active from | Why this default |
|---|---|---|---|---|---|
| `swapMin` | 100000000 | units (1 JJ) | 1 to 100000000000000 (at least `minFee` with the key) | `swapHeight` | Addresses are free, so a limit per sender would limit nobody. The least amount does: there can be no more open locks than JJ. |
| `swapMinBlocks` | 60 | blocks | 1 to 1000000 | `swapHeight` | About an hour: less leaves no time to see the lock become final and to act on the other chain. |
| `swapMaxBlocks` | 10080 | blocks | 1 to 1000000 | `swapHeight` | About a week: a typing error cannot lock coins for years. |
| `swapMaxTime` | 604800000 | ms | 60000 to 31536000000 | `swapHeight` | The same week by the clock. |
| `swapReturnsPerBlock` | 1000 | locks | 1 to 100000 | `swapHeight` | As many as a block can hold transactions, so returns keep up with new locks, and locks that all end together cannot make a block slow. |

**Why it is built this way**

| What could go wrong | Answer | Where |
|---|---|---|
| Blocks come faster than one a minute: the lock ends early by the other chain's clock | it also needs the end time, and a block's time is at most `futureLimit` ahead | rule |
| No blocks for hours, then one: the recipient had no block to take the coins in | it also needs the end height | rule |
| The sender knows the secret and sends a claim with a low fee, to keep the recipient's own claim out of the queues | only the recipient can claim | rule |
| A reorganization brings another lock in the place of the first | the id covers every term; a claim for the first one is then `no-swap` | rule |
| The other chain accepts a secret that this one refuses: its maker takes the coins there, and the recipient can never take the ones here | a secret may have up to 128 bytes here; only chains on the list below | rule and program |
| Fees rise near the end | the recipient can raise the fee of a waiting claim, also without other coins | node |
| An older transaction of the recipient waits, and the claim waits behind it | an address of its own for each swap | program |
| The sender locks, the other side never does | the coins return by themselves; the recipient can give them back at once | rule |
| The secret is shown before the other side is locked and final, or too late | refuse | program |
| One side waits to see where the price goes | short times; it cannot be removed | program |

**Chains that a swap program may use.** This chain is where the secret is used last, so it must accept whatever the other chain accepts (specification, 5.6). Each entry says why that holds. A chain or a contract that is not here is refused, and an entry needs the limit read in
the other chain's own code. Being on the list says nothing about the rest: ends, finality and traps of each chain are the program's own checks.

| Chain | Lock | Secrets it accepts | Why it fits |
|---|---|---|---|
| Nimiq | HTLC account | 32 or 64 bytes, not visible | below 128. The program also needs one hash round and SHA-256: the account can ask for others |
| XRP Ledger | Escrow with a PREIMAGE-SHA-256 condition | up to 128 bytes | the condition holds the length ("cost") next to the hash, and a secret of another length does not match it. The one who locks there writes the condition, so the program writes 32 |
| Stellar | `hash(x)` signer | up to 64 bytes, not visible | below 128 |
| Tron | a contract that takes `bytes32`, such as Boltz's | exactly 32 bytes | fixed by its type |
| *not allowed* | any contract that takes `bytes` without a limit, such as Garden's `HTLC.sol` | any | a secret of 129 bytes would open it there and nothing here |

Limits of the free-tx queue are node options, not consensus parameters: each node chooses them for its own queue.

### Raising the fee of a waiting transaction

Node behaviour, not a block validity rule; each node decides for its own queue. From `feeHeight` on, a transaction sent with `POST /tx` takes the place of a waiting one with the same sender and the same `sira` if

1. both pay a fee, and they are the same in everything but `ucret` and the signature (`replace-terms`),
2. it pays at least a quarter more (rounded up), and at least `minFee` more (`replace-fee`),
3. the sender's balance on the chain covers everything the sender has waiting, with the new fee (`replace-balance`),
4. it is valid in form and signature (`format`, `sig`).

It keeps the place of the old one among the sender's transactions, and nobody's transaction leaves the queue because of it. The limits per sender and for the whole queue do not apply, because nothing is added. The old transaction stays valid:
a miner that has not heard of the new one can still put it into a block, and then the new one can never enter. So exactly one of the two is ever paid.

The wallet command is `raise [sequence number] [--fee <JJ>]`.

What Bitcoin's replacement rules taught (Bitcoin Core, `doc/policy/mempool-replacements.md`), and what follows here:

| Known trouble | Here |
|---|---|
| A replacement can send the money elsewhere, so a payment seen waiting is worth little | Only the fee can change. A waiting payment is still not a confirmed one: a miner can take any valid transaction |
| Tiny raises make every node pass on the same transaction again and again | Rule 2. The quarter bounds the number: from 0.001 JJ, 1 JJ is reached after at most 30 raises |
| Transactions that spend a replaced one are thrown out, after they were passed on for nothing; or they block the replacement ("pinning") | Rule 1 and 3: none of them can become invalid, so none is thrown out and none can block anything |
| A replacement makes the node check many others again | Rule 3 needs sums only; the signature is the only one checked |

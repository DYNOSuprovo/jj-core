# Where the tests come from

Several test files in this directory follow the kinds of tests that mature projects keep. We looked at **what** those projects
test and wrote JJ's own tests from scratch. No test code was copied. The only copied files are the published test vectors in
`vectors/`; see `vectors/README.md` for their source, commit and license.

| JJ test file | Inspired by | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `crypto_vectors.rs` | Project Wycheproof (C2SP/wycheproof); BIP39 vectors (trezor/python-mnemonic); SLIP-0010 spec; RFC 5869, RFC 7914, RFC 8032 | Ed25519 verification (including JJ's stricter rules), X25519 as used for mailboxes, AES-256-GCM as used for envelopes, mnemonic to seed, SLIP-0010 key derivation, HKDF, scrypt | Algorithms JJ does not use (ECDSA over other curves, RSA, ChaCha20) |
| `tx_rules.rs` | bitcoin/bitcoin `src/test` (transaction and amount checks, block subsidy) and `test/functional` (block validity) | Sequence replay and gaps, amount range and overflow, fee floor, balance never negative, supply invariant, reward and halving, tx format and size, a block with an invalid tx is rejected | Scripts, segwit, timelocks: JJ has no programmable spending conditions. UTXO: JJ uses accounts, so double spending is covered by sequence numbers. |
| `name_rules.rs` | namecoin/namecoin-core `test/functional/name_*` (registration, expiry, update, reorg) | Duplicate registration, renewal, expiry, name format, price, transfer authority, names across a reorg | Arbitrary values stored on a name: JJ names point to an address, a site and a mailbox |
| `bridge_rules.rs` | EIP-2 (low-S signatures); ed25519-dalek `verify_strict` notes on weak keys; ENS docs (registry, NameWrapper, base registrar expiry) | Name bridge reading rules without a network: majority of several endpoints, malformed replies are unknown (never "no such name"), expiry, tombstone and maximum record age, verified / unverified / suspended state, high-S EIP-191 and weak-key ed25519 signatures refused | Reading the networks themselves (covered by the mock-RPC suites `e2e/bridge-*.mjs`) |
| `rule_heights.rs` | Activation-height tests in bitcoin/bitcoin (BIP heights) and monero-project/monero (hard-fork heights) | Each `*Height` rule in `rules.json`: old behaviour one block before, new behaviour at the height | |

## Known gaps

These tests are marked `#[ignore = "known defect: ..."]`. Each one fails under `cargo test -- --ignored` until its issue is fixed.

- **No commit–reveal for names.** A miner who sees a name registration in the queue can register the same name first.
- **No consensus limit on transactions per block.** The honest miner stops at 200, but a block with more is accepted.

## Envelopes, mail, sites, wallet gateway, name bridge

### Envelopes and mail

| JJ test file | Inspired by | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `envelope_security.rs` | signalapp/libsignal `rust/protocol/tests` (session, sealed-sender and ratchet test kinds). AGPL-3.0: ideas only, no code or vectors copied. General sign-then-encrypt literature (D. Davis, "Defective Sign & Encrypt", 2001). | Wrong mailbox key cannot open; tampering with every envelope field (`gecici`, `iv`, `etiket`, `icerik`, field mixing between envelopes) is rejected; tampering with the signed inner record (`kimden`, `konu`, `metin`, `zaman`, `imza`) shows "signature invalid"; an envelope for A does not open for B and cannot be re-addressed; a fresh ephemeral key and IV in each of 2000 envelopes; the same plaintext sealed twice differs; the sender's long-term keys (its mailboxes, its signing key raw or converted to X25519) cannot open what it sent; mailbox manifest: another signer, edits after signing, bad versions, malformed fields, site and mailbox manifests not interchangeable; `read_address` catches every one-character error, swaps, insertions, deletions and mixed case | Double ratchet, prekeys (X3DH), sessions, group sessions, safety numbers: JJ has none of them (one fixed mailbox key per account; see known limits). Deniability: JJ signs the sender on purpose. Low-order X25519 keys: already in `crypto_vectors.rs`. |
| `e2e/mail-privacy-test.mjs` | General e-mail security practice (OpenPGP / Autocrypt style test ideas: no plaintext at the relay, tamper and forgery detection, replay, size limits). Ideas only. | Two nodes and two Rust wallets: subject, body and message text appear in no file of either node, in no node log and in no JSON body the nodes serve (`/mail`, `/envelope`, `/mail-summary`, `/mail-ids`, `/mail-fetch`, `/mailboxes`, `/status` ...); no sender or recipient address in stored or served mail records; tampered envelopes are not shown, a forged sender is shown as "SIGNATURE INVALID"; mail and messages under the wrong tag do not show up; on a strict-fee chain unstamped, wrongly stamped and too-weak stamps are rejected for mail, messages and mailbox announcements; size limits (400,000 / 400,001 characters for mail, 20,000 / 20,001 for messages); malformed tags; replay to the same node, to the peer and as a peer is stored once; a mailbox announcement is not replaced by another signer or an older version; 500 mails per mailbox tag | SMTP, MIME, DKIM/SPF, attachments, read receipts: JJ mail has none of them. |

#### Known gaps (PR 2)

Marked `#[ignore = "known defect: ..."]` (Rust) or printed as `KNOWN DEFECT` (e2e, not counted as a failure):

- **A signed mail can be forwarded as if it were addressed to someone else.** The signed inner record does not name the recipient, so B can re-seal A's signed mail to C and C sees a valid signature from A (`signed_mail_forwarded_to_a_third_party_is_not_shown_as_addressed_to_them`).
- **One mail stamp, many stored copies.** The mail stamp covers the tag and the content but not the `iv`, and the node tells mails apart by the raw `iv` text. A replay with a re-spelled `iv` (upper case: still opens; or invalid) is stored again without new work, so a single stamp can fill a mailbox up to its 500-mail limit and the recipient sees duplicates (e2e replay checks; `envelope_fields_must_be_canonical_lower_case_hex`).
- **The `icerik` / `etiket` boundary is not checked.** Moving bytes between the two fields gives a different envelope that opens to the same text (`tag_must_be_exactly_16_bytes`; low impact).

#### Known limits (documented by passing tests, TEST-PLAN section 0)

- **No forward secrecy on the recipient side (#5).** If a mailbox key leaks, every old envelope to that mailbox opens (`known_limit_no_recipient_forward_secrecy_leaked_mailbox_key_opens_all_old_envelopes`).
- **Mail tag is constant per mailbox (#6).** The message tag changes daily. Both are computed from the public mailbox key, and mailbox manifests are public, so tags map back to owners (`known_limit_mail_tag_is_constant_per_mailbox_while_message_tag_changes_daily`).
- **No padding (#7).** Ciphertext length equals plaintext length (`known_limit_no_padding_ciphertext_length_equals_plaintext_length`).

### Sites and the wallet gateway

| JJ test file | Inspired by | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `site_rules.rs` | vgrichina/web4 (gateway, `test/app.test.js`) and the web4 contract examples (web4-min contract). Ideas only, no code copied. General URL-path handling practice (RFC 3986 percent-decoding, overlong UTF-8 path tricks). | Site manifest: signed by someone else, changed after signing, broken shapes, legacy single-file form; 500 files at the limit and 501; `index.html` required; path rules table (`..`, `.`, leading `/`, `\`, empty segments, 200 / 201 UTF-16 units); entry fields; 5 MB and 30 MB at the limit and one byte over; content type table; site proof known values; `parse_percent` table (single decoding, `%2e%2e`, double encoding, invalid escapes, overlong UTF-8, no panic inside a multi-byte character) | web4 resolves a page by calling the contract method `web4_get` for every request; JJ sites are static files listed in a signed manifest, so there is no contract code to test |
| `e2e/site-serving-test.mjs` | web4 `app.test.js`: requests made with a chosen `Host` header (`test.near.page`), passthrough content type for a CSS asset, status codes for missing pages | Content types (html, js, css, png, unknown, no extension), `x-jj-hash` / `x-jj-version`, single-page fallback and 404 for missing assets, missing site and unregistered name pages, `<name>.jj.localhost`, `<jj1>.localhost`, `<88-hex>.localhost` and `/s/` forms, info text for other hosts, `sandbox allow-scripts` CSP on `/s/` only, 302 for `/s/<name>`, host confusion (case, trailing dot, nested names, user@host), 46 escape paths at three entry points plus node-port paths, not-listed / not-owner / changed manifests, a file changed on disk, header injection through the signed content type, `/site-proof` salt rules, `siteIstek`, old-version and rollback, a 5 MB file, stray-file deletion, a site following its name after a transfer | web4 IPFS / NEARFS `bodyUrl` and the configurable IPFS gateway: JJ serves only files stored on the node. web4 caching rules (1 minute for HTML, 1 day for assets, `cacheControl` override): JJ always answers `no-store`. Preloads (`preloadUrls`): JJ pages have no server-side step. |
| `e2e/gateway-adversarial-test.mjs` | web4 `app.test.js`: login and logout flow, contract call through the wallet (POST redirects to the wallet's sign page with method, args and deposit), call with a key held in a cookie | The JJ counterpart of "a page asks the wallet to act": spoofed Origin and Host, nested names, case and trailing dot; an unapproved payment never reaches the chain; the gateway port is not the node API; one approval gives one result (double approve, simultaneous results); replayed request ids and replayed mail; amount formats shown to the window equal the amount sent on chain; pay to self; 40-request total; `/.jj/ag` without balances or addresses | web4 login cookies (`web4_account_id`, `web4_private_key`) and the app-specific function-call key: JJ never gives a page a key or a session; every job goes through the wallet window. NEAR gas and attached deposit: JJ has neither. Form-encoded nested arguments: the gateway accepts only five fixed JSON jobs. |

#### What applies from web4, what does not

- Applies: requests routed by `Host` (each site on its own subdomain), correct content type per file, clean status codes for missing pages, a page asking the wallet to act and the user approving it outside the page, and the result coming back to the page.
- Does not apply: contract code producing pages (`web4_get`), preloads, IPFS or NEARFS bodies, cache lifetimes, session cookies and app keys held by the browser, gas and deposits, testnet / mainnet domain pairs (`.near.page` / `.testnet.page`).
- Added for JJ (web4 has no counterpart because its files come from a contract call, not from a path on a node): path escape, content hashes, signed manifests and versions, stake, stray files, site proof.

#### Known gaps (PR 2, sites and gateway)

Marked `#[ignore = "known defect: ..."]` (Rust) or printed as `KNOWN DEFECT` (e2e, not counted as a failure):

- **Header injection through the signed content type.** `verify_site` accepts any `tur` up to 80 UTF-16 units; the node writes it raw after `content-type: `. A site owner can add response headers and, with an empty line, push the `/s/` sandbox CSP header into the body (`content_type_with_control_characters_is_rejected`; site-serving-test).
- **A stored file is not re-hashed when served.** A file changed on the node's disk is served under the old `x-jj-hash` (site-serving-test).
- **`/pay` (test faucet) has no key and no origin check.** Any page in the browser can make a cross-site text/plain POST to the node port and spend what the node mined to its own identity (gateway-adversarial-test).
- **`parse_percent` accepts a sign after `%`.** `%+1` decodes to byte 0x01 (`parse_percent_rejects_a_sign_after_percent`; low impact: it cannot produce `.`, `/` or `\`).

### Name bridge and binds

| JJ test file | Sources (read for ideas or spec values; no test code copied) | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `bridge_signatures.rs` | EIP-191 (signed data standard, version 0x45 "personal_sign"); EIP-2 (low-S rule for Ethereum signatures); EIP-137 (ENS namehash, including the two example values printed in the EIP); Ethereum Yellow Paper (address = last 20 bytes of keccak256 of the public key); SEC 2 (secp256k1 group order n); RFC 8032 and the Solana wallet `signMessage` description (plain ed25519 over the message bytes); draft-msporny-base58 (base58 examples); BIP-173 and BIP-350 (Bech32 / Bech32m checksum, written again in the test from the BIP text); ideas from the ENS and Unstoppable Domains test suites (namehash nesting, label rules, one name per resolver path) | EIP-191 hash with byte length; signer recovery with v = 27/28 and 0/1; malformed and out-of-range signatures; high-S malleability; Solana signature check, wrong signer, s + L, small-order key; base58 round trip; a binding record cannot be moved to another name, network, JJ address, time or signer; record field rules; no age limit at decode time; ENS namehash computed independently; one reader per bridge name; `bag` tx: reward must be an address, stamp missing / malformed / too weak / moved, valid stamp, one live reward address per identity; jj1 addresses: encoder equals a spec encoder, every single-character error, deletion, insertion, swap, wrong prefix, Bech32 instead of Bech32m, wrong version, wrong length, non-zero padding, mixed case | Reading names from Ethereum, Base, Kaia, Polygon and Solana (needs RPC; covered by `tests/e2e/bridge-*.mjs` with mock RPCs); owner change, re-read, `hizmet.jsonl` reload and "old-version" / future-time rules (node internals, not public API; covered by the e2e suites); UTS-46 name normalisation (JJ accepts only lowercase ASCII names, so there is nothing to normalise) |

Expected values are computed inside the test from the spec algorithms (keccak256 from the `sha3` crate, secp256k1 signing from the
`secp256k1` crate, ed25519 from `ed25519-dalek`), not taken from other repositories. The only literal vectors are the ones printed in
the specifications themselves: EIP-137 (`eth`, `foo.eth`), draft-msporny-base58 (`Hello World!`, `0000287fb4cd`) and the secp256k1
order n from SEC 2.


- `eip191_high_s_rejected`: `bridge::eth_signer` accepts the high-S twin of a signature (s' = n - s, v flipped) and recovers the same
  signer. Off-chain only (bind records live in `hizmet.jsonl`); not consensus-relevant.
- `sol_small_order_key_rejected`: `bridge::sol_sig_valid` uses ed25519 `verify`, not `verify_strict`; for the identity public key the
  "signature" R = identity, s = 0 is valid for every text. Off-chain only; not consensus-relevant.


- `bind_record_has_no_age_limit_at_decode_time`: a binding record has no maximum age. The node only refuses records more than 10
  minutes in the future and records not newer than the one it holds for that name. When the owner changes, the node deletes the
  entry entirely (`bag-sil`, no tombstone with the last time), so if the name later comes back to the same owner, anybody holding an
  older record of that owner can submit it again and re-point the name to the old JJ address without the owner signing anything new.

## Blocks, payouts, invariants, finality, bridge paths

### Blocks, difficulty, reorgs, payouts, invariants

| JJ test file | Sources (read for ideas only; no test code copied) | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `block_rules.rs` | monero-project/monero `tests/core_tests` (ideas: block validation chaingen cases — wrong height, bad proof of work, duplicate block, timestamps in the past / too far ahead, alt-chain switching to the heavier chain, double spend across alt chains, txs returning to the pool after a reorg); monero `tests/unit_tests` (difficulty computation on fixed timestamp / work series); bitcoin/bitcoin `src/test/pow_tests.cpp` (ideas: retarget clamps at x4 and /4, minimum difficulty, known series) and the timewarp discussion (BIP 94 / "great consensus cleanup": timestamps pushed forward to lower difficulty) | F023 wrong `yukseklik` ("height", untimed and timed); F026 untimed bad proof of work ("bad-pow": no zero bits, fewer bits than claimed, claimed difficulty below the chain's, missing or non-numeric `zorluk`); F031 wrong `is` (higher, lower, zero, negative) and a hash that does not reach `is`; non-integer / missing `is` or `zaman` ("rules"); F032 same block twice and a different body with a known hash ("exists"); F030b time-behind boundary (parent - 1, parent, parent + 1) and no lower bound after an untimed parent; F063 custom `futureLimit` (60 s and 0, both edges) and the 2 h limit before `timeHeight`; F043 `next_work` on known series (fewer than 4 blocks, steady, x4 and /4 clamps at and beyond the edge, minimum 16, oldest block's work excluded, floor(x + 0.5) rounding, default 2^difficulty); F056 window 5 vs 20 and `blockTime`; untimed blocks end the window; F275 SHA-256 blocks excluded after `randomxHeight` (H, H+3, H+4, H+5); timewarp bound (simulated miner, timestamps always within the 3-minute rule: honest, max-forward, 110 lag/jump cycles); heavier-but-shorter fork wins, equal work keeps the first seen (both orders); double spend across forks with balances and queue following each switch back and forth; F046/F071 reorg beyond `stateDepth` (5 and the default 300) is "unknown-parent", reorg of exactly `stateDepth` works; malformed blocks (hash, parent, payout list shapes and amounts, non-object txs); payout order is not a rule; odd accepted forms (non-array `txler`, missing `kazan`) | RandomX hashing (256 MB machine, slow; the RandomX schedule is in `rule_heights.rs`, RandomX blocks in `rx-chain-test` / `mining-test.mjs`); Monero block weight and median-based penalty (JJ has no block size rule: TEST-PLAN #3, already an ignored test in `tx_rules.rs`); ring signatures, key images, RingCT (JJ is an account chain with open amounts; double spend is the sequence number); median-of-60 timestamp rule (JJ compares with the parent only; tested as such) |
| `payout_rules.rs` | monero `tests/unit_tests` (ideas: reward / emission checked against independently computed numbers); bitcoin/bitcoin mempool tests (`mempool_tests.cpp`, `test/functional/mempool_limit.py`: ideas: eviction of the lowest fee, ordering by fee, a sender's chain kept in order) | F257 share table (half to nodes, table order), 0.6 threshold inclusive, proportional shares with floor rounding, remainder to the miner, sum = reward + fees, written order, reward addresses (redirect, empty, merge, miner as member), halving and tail emission, 500 random score tables (sum, bounds, payee set); payouts use the parent's scores, failed probes drop a node below 0.6; F017/F018/F019 probe rules (non-prober, forged sender, unknown kind, strict `dugum` / `basari` format, loose JavaScript truthiness, check order); F082 `fee_order` (first 20 system txs, then fee, per-sender order, ties); F080 `remove_cheapest` / `cheapest_fee` (probes never evicted, only a sender's last tx, ties: latest leaves); F084 `next_time` | Bitcoin package / CPFP relay (JJ has none: a high fee behind its own low fee waits, documented); replace-by-fee (one tx per `sira`, no replacement) |
| `invariants.rs` | Property-based testing practice (QuickCheck / proptest style, written by hand with a seeded xorshift64* PRNG, no new dependency); bitcoin `test/functional/feature_block.py` and monero core_tests reorg ideas for random forks | ~200 blocks of random transfers, name registrations, name transfers and probes, built by the honest builder (queue -> `candidate`), with random forks of depth 1-3 that win or tie, fork blocks reusing sequence numbers; after every block and finally for every stored state: supply = sum of balances, supply + burned = minted, no negative balance, per-sender `sira` 0,1,2,... and state `seq` = count, payouts = subsidy + fees per block, balances and name owners = an independent replay; no mined tx stays queued | Long-range expiry of names (one year = 525,600 blocks; expiry is in `name_rules.rs`) |

All numbers asserted for payouts and difficulty were computed independently (same f64 operations in the same order) before writing the
tests; the timewarp bounds come from the same simulation model the test runs (measured: max-forward lowest work 0.853 of the equilibrium,
lag/jump lowest 0.349, highest long-run block rate 1.0014 of the target).


- `block_rules.rs` `fractional_difficulty_should_not_inflate_chain_work` (NEW, consensus: fork choice, untimed rule only): `zorluk` may be
  fractional; the proof is checked with `zorluk as i64` zero bits but the block is credited `2^zorluk` work. A block claiming 1.99 with a
  1-bit proof weighs 3.97 instead of 2 and displaces the first seen block at the same height. Up to ~2x weight per block for the same
  proof. Not reachable on a chain well past `timedHeight` (+ `stateDepth`); reachable on any network still under the untimed rule.
- `block_rules.rs` `fields_outside_the_hash_should_not_be_accepted` (NEW, malleability, no state effect): top-level fields outside the
  hash preimage and a non-array `txler` are accepted and stored under the original block id; the node re-broadcasts the block as received.
- `payout_rules.rs` `unpaid_bind_txs_from_anyone_should_be_evictable` (NEW, queue availability, not consensus): `bag` txs are fee-free
  system txs that are never evicted; anyone can make them (zero balance, 20-bit stamp). A queue full of them answers every paying tx
  "queue-full".


- Reorgs deeper than `stateDepth` (default 300) are impossible ("unknown-parent"), even onto a heavier chain: without finality, two nodes
  separated for longer than that never converge without a resync.
- The time rule compares with the parent only (no median); the first timed block after an untimed parent has no lower bound.
- Payout order in `odeme` is not a rule: the same block content has several valid encodings (different ids, each needs its own PoW).
- A block without `kazan` pays the literal account "undefined"; a non-array `txler` counts as no txs (possible divergence from the
  JavaScript prototype, not verified).
- `fee_order`: a sender's high-fee tx waits behind its own low-fee tx (no child-pays-for-parent).

### Finality

| JJ test file | Sources (read for ideas only; no test code copied) | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `finality_rules.rs` | CometBFT `consensus` tests (ideas: +2/3 quorum edges, votes from non-validators and invalid signatures ignored, duplicate votes counted once, conflicting votes / equivocation evidence, the locking rule "do not switch away from a locked block"); CometBFT `evidence` package (ideas: duplicate-vote evidence = two signed votes by one validator for different blocks at one height); Ethereum consensus-specs tests (ideas: Casper FFG finality, "finalized checkpoint never reverts", fork choice must descend from the finalized checkpoint; slashing conditions: double vote and surround vote) | 2/3 threshold edges (`valid * 3 > members * 2`, exactly 2/3 not enough) for 1 to 9 members; empty member list; non-member votes; bad, malformed and misattributed signatures; duplicate votes; unknown block; a heavier fork without the finalized block is not switched to; finalized height never decreases; a lock on a side block that extends finality moves the tip; double vote at one height (equivocation) accepted (known defect); conflicting lock at the same height moves the tip off the finalized branch (known defect); conflicting lock at a greater height reverts the finalized block (known defect); `finalityMembers` read by `Config` (Chain side of F069) | Validator sets with weights / stake (JJ members are equal, chosen by probe score); rounds, prevote/precommit, timeouts and proposer rotation (JJ has one vote per block, PoW chooses the block); slashing penalties (JJ has no stake); node-level rules (`members()` from probe scores, `finality_check` overwriting `finalityMembers`, `add_sig` cache, `finality_sign` one vote per height, `kilit.json`) are private to the node and belong to e2e |


- `double_vote_same_height_conflicting_lock_refused`: no equivocation detection; with 4 members, 2 members voting for both A2 and B2
  give two locks at height 2. No evidence is kept.
- `conflicting_lock_same_height_does_not_move_tip`: a lock on a block at the same or lower height that does not contain
  `finality_tip` leaves `finality_tip` unchanged but moves the tip to that block (`Chain::finality`, `switch_tip`).
- `conflicting_lock_greater_height_refused`: a lock on a higher block that does not descend from `finality_tip` replaces
  `finality_tip`; the earlier finalized block is reverted. Needs no same-height double vote.

### Bridge paths, per network

| JJ test file | Sources (read for ideas only; no test code copied) | What it covers in JJ | Not applicable to JJ (and why) |
|---|---|---|---|
| `e2e/bridge-paths-test.mjs` | ENS docs (ENSIP-1 / EIP-137 registry -> resolver -> addr; ENSIP-15 name normalisation: upper case folds to lower case; the .eth registrar expiry and grace period, during which registry records stay); Basenames and Kaia Name Service (same registry layout as ENS); Unstoppable Domains "resolve domains" docs (ERC-721 `ownerOf`, Polygon first, then Ethereum); Solana Name Service docs (name account header: parent, owner, class; names do not expire); Unicode TR #39 (confusable / homograph characters); general oracle-trust and RPC-failure test practice (lying source, no answer, malformed answer, outage) | For each of six paths (ENS .eth, Basenames .base.eth, Kaia .kaia, UD on Polygon .polygon, UD on Ethereum .x, SNS .sol): bind with a key the mock says owns the name, the binding spreads, then `jjnet msg-send`, `mail-send` and `send` to the NAME from another node arrive in the bound JJ wallet (exact balance). Per network: unbound name refused (no tx made), older record replay, signature moved to another name, wrong network signature type, upper case (cannot be bound; wallet lowercases), Cyrillic homograph (cannot be bound or sent to), attacker wallet receives nothing, owner change -> drop -> sends refused -> new owner's wallet receives. ENS-style registry-owner transfer with unchanged address record and expiry (known defects). Replay after unbind on all six (known defect). Lying RPC on one node: that node accepts (known defect), honest nodes refuse it and keep delivering to the real owner. RPC hang: `/bind` ends "unreadable" after the node's timeout, node stays responsive, verified binding kept. Malformed replies (not JSON, no result, HTTP 500, too-short result). Outage while the name changes hands (known defect). Re-check period (`--bind-renew`): lookups do not hit the RPC, one re-read per period, drop within one period. A node joining later pulls bindings by polling (F161). `/bridge` page lists the networks and builds the same text the node verifies. Optional `--live`: forged bindings for real vitalik.eth / bonfida.sol are refused as not-owner. | Real ENS UTS-46 normalisation of non-ASCII names (JJ accepts only lowercase ASCII names, so it is checked as "refused", not normalised); tokenized .sol names (owner is the token program; the node does not follow the NFT, so it cannot be bound: already in bridge-sol-test); wallet-extension signing in a browser on `/bridge` (needs a browser wallet; the page is checked as text only); on-chain effects (the bridge writes nothing to any chain) |

All RPCs in the default run are mock servers inside the test (ports 7720-7739, one set of five per node, sharing one "chain" state);
nodes use ports 7700-7704 (gateways 7710-7714); `--live` adds node 7705.


- **ENS-style transfer is not seen.** For .eth / .base.eth / .kaia the node reads only `registry.resolver(node)` and `resolver.addr(node)`
  (bridge.rs:162-167) and never the registry owner. If the name is transferred and the address record is left as it was, the binding stays
  and messages, mail and payments keep going to the old owner's JJ address until the new owner changes the address record.
- **Expiry is not read.** No expiry call is made for ENS-style names; an expired name whose records are still on chain binds and keeps its
  binding. (UD and SNS names do not expire: not applicable.)
- **No tombstone after unbind.** The unbind (node.rs:1586-1588) deletes the entry; when the name comes back to the same owner, anyone can
  replay that owner's older, superseded record (public via `GET /binds`) and re-point the name to the old JJ address. All six networks.
- **One RPC is trusted.** A node whose single endpoint lies accepts the attacker's binding; sends through that node go to the attacker.
  Honest nodes re-verify and refuse it (checked as ok).
- **Stale binding during an outage.** The re-check keeps a binding while the RPC cannot be read (node.rs:1552, `Err(_) => {}`), with no
  maximum age; if the name changed hands meanwhile, sends keep going to the previous owner until the RPC is readable again.
- **A malformed reply counts as "no such name".** A well-formed JSON reply with a too-short result (or a .sol record under 96 bytes) is read
  as `Ok(None)`: a new binding gets "no-name" instead of "unreadable", and an existing verified binding is dropped (`bag-sil` on disk); it
  comes back only if a peer still holds it.

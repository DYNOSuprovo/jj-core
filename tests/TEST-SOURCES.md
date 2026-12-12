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

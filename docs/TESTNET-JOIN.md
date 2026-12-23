# Join the test network

**It does not run yet.** When it starts, the announcement names the four values below.

Before you start:

- **The coins have no value and never will.** Do not buy or sell them. Nobody from this project will offer you any.
- **The network can be reset at any time.** Then names, sites, mail and balances are gone. Keep nothing here that you need.
- **At first the project runs all finality members and all three probers.** "Final" then means only that the project's own nodes agree, and the scores are the
  project's word. Your node still checks every block and every rule itself. [`TESTNET.md`](TESTNET.md), "When outside operators join", has what changes with each outside
  operator, and the public list shows how far that is.
- Use a new wallet. Never type the 24 words of a wallet that you use elsewhere.
- It is experimental software without an outside audit. Best on a computer or virtual machine without important data.
- Others see your IP address, as in every network of this kind. Your node also stores sites, encrypted mail and messages of strangers and passes them on.
- Text that you publish is public for good, also after a reset: others may have copies.

You need 64-bit Linux (Ubuntu 24.04, Debian 13 or newer) or Windows on an Intel or AMD processor, 4 GB of memory, of which the node uses 0.6 to 1 GB, and 10 GB of disk.

## Start a node

1. Get the program: a signed release, checked as in [`RELEASING.md`](RELEASING.md), "Checking a download"; or build it from source (README.md, "Build").
2. Take the **network name**, the **rules hash**, the **address of a node** with its identity, and the **program version** from the announcement. Compare the
   rules hash in both places where it is published.
3. The easy way: `jjnet setup` opens a page that asks for the rules hash and the address of a node, and starts the node
   ([`JOINING.md`](JOINING.md)). Or start it yourself in a new directory:
   ```
   jjnet node --port 7801 --data ./jj-testnet --network <name> --rules-hash <hash> --peers <identity>@http://<host>:<port> --mining-thread 0
   ```
   The node fetches the rules, accepts them only with exactly that hash, and loads the chain. With `--mining-thread 1` it also mines and earns test coins;
   that keeps one processor core busy.
4. `http://127.0.0.1:7801/status` shows `yukseklik` (your height) and `rulesHash`. The height should grow by about one a minute once it has caught up.

Next time the same command in the same directory is enough. A start reads the whole chain, which takes some seconds to minutes. Do not edit or copy the files in between: then the node checks the whole chain in full again, which can take an hour.

## Wallet

```
JJ_DATA=./jj-test-wallet jjnet create --network jj-fable-test-1
JJ_DATA=./jj-test-wallet jjnet balance
```

`JJ_DATA` keeps the test wallet away from any other (Windows: `set JJ_DATA=...` first). The wallet talks to your own node on port 7801. There is no faucet: mine a
little, or ask the maintainer for a few coins.

## Help to finalize blocks

A node that others can reach can become a finality member:

1. It needs a public address and one open port. Add `--public-port 7821 --address http://<your host>:7821` and open **only** 7821 in your firewall, never 7801 or 7811. For a server of its own
   there are scripts: [`TESTNET.md`](TESTNET.md).
2. Tell the maintainer the address. The probers have to add it to their lists.
3. After about an hour `puan.mesaj` in `/status` shows a score for your `adres`. From 0.6 on the node signs.

This is what the network needs most: with members that the project does not run it can no longer finalize alone, and later not stop finality either. Three nodes of one person count as one
operator, so please say if you run several.

Then others depend on it: let it run, follow the announcements, install new rules files in time (a node without them ends up on a chain of its own), and never run
one data directory on two computers.

## Found something?

A security problem: privately, as [`SECURITY.md`](../SECURITY.md) says, also when it is "only" the test network. Anything else: an issue, with version, height and the lines of the log around
it. Attacks on your own nodes are welcome. Do not flood other people's machines; write to us first if you want to test that.

## Leave

Stop the program and delete the directory. If your node was a finality member, say so before: it is one less that votes. If it has a bond, run `jjnet unbond --identity <directory>/kimlik.json --expect-network <network>` first and
keep the node running until the bond is back, two days later.

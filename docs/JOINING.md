# Joining a network

**There is no public JJ network yet, and no checkpoint key.** The list inside the program names one network, `jj-fable-test-1`, a test
network whose coins have no value. It is planned: you cannot join it from the list yet. Today you can join a network that
somebody you know runs, or start a private one of your own to try things out. When a public network exists, a release will list it.

## The short way

Put the `jjnet` file anywhere and start it. Check the download first, see [`RELEASING.md`](RELEASING.md), "Checking a download".

- `jjnet setup` opens a page in your browser and asks: which network, which folder, mine or not. It shows what it checked and starts the node.
- `jjnet` alone does the same, if you start it yourself in a terminal and this computer has no JJ folder yet (`JJ` in your home folder, or
  `JJ_DATA`). In a script, or once the folder exists, it prints the help text as always.
- The page is in English or Turkish, as your browser is set. `TR` / `EN` at the top changes it.
- On Windows you can also double-click the file. The first time it opens the setup. Once a node was set up, it starts that node, and asks which one
  if there are several. Only nodes that the setup made on this computer count: a folder that you got from somebody else is not started this way.
  If it runs already, it says so. The window tells you that
  the node runs, at which block it is, and how to stop it. If it ends with an error, its window waits for a key, so that you can read why.
- `jjnet setup --terminal` asks the same questions in the terminal, in English. This also happens over SSH and on a Linux machine without a display.
  `--no-open` prints the address of the page and opens no browser.

In the examples, write the name of the file you downloaded instead of `jjnet`.

The page is served by the program, for this computer only, and closes once the node runs. Its address works once. If somebody else used it
before you, the page says so: close the program and start again. **Neither the page nor the questions ask for a password or the 24 words.**
Whatever does is not ours. The wallet is separate: `jjnet create --network <name of the network>`.

The node runs while its window is open. Ctrl+C stops it. To start it again, double-click the file (Windows), or:

```
jjnet node --data <folder>
```

The folder remembers the port, the addresses you gave and whether to mine (`join.json`). Options on the command line win. If you
chose the proposed folder, `jjnet mine` also uses it: that starts the same node, mining for your wallet's address.

Nothing is set up to start with the computer, and no port is opened to the internet.

## What you need from the other side

To join a network that is not in the list, ask the person who runs it for:

1. the **rules hash** (64 characters), or the rules file `rules.json`;
2. the **address** of at least one node, such as `http://203.0.113.5:7801`.

Get the hash from a person, not from the node: the address may be somebody else's. The program takes only rules with exactly this hash. With a
file and no hash, compare the hash that the page shows.

Such a network has no checkpoint. Your node checks every block, but if all nodes it meets belong to one dishonest person, they can show it
another chain with the same rules. Use addresses from people you trust, more than one if you can.

## Networks in the list

For a network in the list the program already knows the rules hash, the addresses of some nodes (seeds) and a **signed checkpoint**: the height
and hash of a block that was final, signed with a checkpoint key of this program.

```
jjnet node --join <name> --data <folder>
```

- The rules come from a node or a file and must have the known hash. Anything else is refused.
- Up to the checkpoint's height the node takes only blocks that lead to that block. A chain without it is never followed, however long it is.
- Until the checkpoint block has arrived the node does not mine. `/status` shows `entryCheckpoint` and whether it is `reached`.
- The checkpoint says nothing about the blocks after it. There the usual rules decide: proof of work, and finality if the network has it.

| What you see | What it means |
|---|---|
| `CHECKPOINT MISSING` | The program has no valid signed checkpoint for this network. Use a newer release, or a checkpoint file from the people who run the network: `--checkpoint-file <file>` |
| `CHECKPOINT REFUSED` | The file is not signed with a checkpoint key, was changed, or is for another network. Do not use it |
| `... days old` | The checkpoint counts, but only your peers vouch for the blocks after it. Get a newer release of the program, or a newer checkpoint from the people who run the network |
| `PEER REMOVED (its chain does not contain the checkpoint block ...)` | This node follows another chain. Yours goes on without it |
| `BRANCH LEFT` | Your node had followed another branch, from before it knew the checkpoint, and gave it up. See "If your node left a branch" |
| `CHECKPOINT CONFLICT` | The folder already holds a chain without the checkpoint block. Ask before you go on; the message says what to move away |
| `OTHER RULES` | The rules carry the name of a known network but are not its rules |

### Starting without a checkpoint

`--trust-peers-from-genesis` starts a node on a listed network without one. It means: *I trust the nodes I connect to to show me the right chain.*
If somebody tells you to use it, ask why. If there is a valid checkpoint, it is used even with this option. The folder remembers the decision.

### If your node left a branch

A node that has been running since before its checkpoint can find that it was on another branch. It then goes over to the chain with the checkpoint block and
says so: `BRANCH LEFT` in the log, and `entryCheckpoint.left` in `/status` (also after a restart), with the height and hash of the highest block of the branch,
the last block both have in common, and the reason. **Payments that are only on that branch do not count.** If you received money or registered a name meanwhile, look
whether it is on the chain now.

The blocks of the branch are not deleted. They are in `zincir.jsonl.left-<height>` beside the chain file, one per line, starting at that height. The node never reads this
file again. Keep it if you want to ask somebody about it; otherwise you may delete it.

### Later

`join.json` keeps the checkpoint your node started with. A newer release can bring a higher one, which then replaces it; a lower one never does.
Keep the file with the rest of the folder. The supervisor's backup has it.

## A private test network

Choose "Start a private test network", a name, and the seconds per block. Your node makes the first block and the rules. Its coins exist only
there. Others join with the rules hash, which the last page shows, and an address they can reach: start your node with `--public-port <port>`
for that (see [`src/node.rs`](../src/node.rs)), and open that port only if you want strangers to reach it.

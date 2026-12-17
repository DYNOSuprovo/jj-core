# A test network node in a container

For a machine that also does other work, where [`server/setup.sh`](../server/setup.sh) does not fit: it wants a machine of its own. Run once like this, on 2026-12-17: a seed without mining and two
probers on an x86_64 host with Docker. [`docs/TESTNET.md`](../../../docs/TESTNET.md) explains the network itself and what one person's machines can show.

**Before you start**

- Strangers who find the network also find the address of everything else on this host, and may attack it. Do not announce such a seed; give a public network a host of its own.
- The node keeps and serves mail and sites of other people. A volume has no size limit here: look at `docker system df -v` every week.
- Docker opens a published port past `ufw`.
- If connections arrive through Docker's own proxy, all visitors have one address inside the container, and the limit of 8 connections for one address hits them together. The node's log shows which addresses arrive.

In the commands, `<host>` is the public IPv4 address, `<name>` the network's name, `<hash>` the rules hash.

## Image

Put the Linux file of a release here under the name `jjnet` and compare its hash with `SHA256SUMS` ([`docs/RELEASING.md`](../../../docs/RELEASING.md), "Checking a download").

```
sha256sum jjnet
docker build -t jj-testnet .
docker run --rm jj-testnet --version
```

## Keys and rules

Each prober makes its key where it stays. The command prints only the address.

```
docker volume create jj-prober
docker run --rm -v jj-prober:/data jj-testnet prober --key /data/prober.json --address
```

With the three addresses, make and check the rules as in TESTNET.md, "Phase 1", step 4. Then put the file into the seed's volume:

```
docker volume create jj-seed
docker run --rm -i -v jj-seed:/data --entrypoint sh jj-testnet -c 'umask 077; mkdir -p /data/node; cat > /data/node/rules.json' < rules.json
```

## Start

```
docker network create jj-testnet
COMMON="--init --restart unless-stopped --network jj-testnet --cap-drop ALL --security-opt no-new-privileges --read-only --tmpfs /tmp:size=64m
  --pids-limit 256 --cpu-shares 128 --log-opt max-size=10m --log-opt max-file=3"

docker run -d --name jj-seed $COMMON --cpus 1 --memory 1g --memory-swap 1g -p <host>:7821:7821 -v jj-seed:/data jj-testnet \
  node --port 7801 --data /data/node --name seed --network <name> --rules-hash <hash> \
  --public-port 7821 --address http://<host>:7821 --p2p-encryption require --mine 0

docker run -d --name jj-prober $COMMON --cpus 0.25 --memory 256m --memory-swap 256m -v jj-prober:/data jj-testnet \
  prober --nodes http://jj-seed:7821 --key /data/prober.json --interval 300
```

- **Publish 7821 only,** never 7801 or 7811. There is no `--faucet` here, and none may be added.
- `--mine 0`: many providers forbid mining. Somebody has to mine elsewhere.
- Memory: without mining the node keeps at most two RandomX keys, about 540 MB from block 2,113 on. 1 GB is not enough for a node that mines (815 MB for a moment at each key change). The 256 MB of the prober are an estimate.
- Several probers on one host count as several columns, but the host decides them all. Two of three here means: this host alone decides every score.
- A node that others cannot reach gets no score. Finality needs three scored nodes, so a network with one seed has none yet.

A miner at home, which needs no open port. `<identity>` is the seed's `adres` in `/status`:

```
jjnet node --port 7951 --data <folder> --network <name> --rules-hash <hash> --peers <identity>@http://<host>:7821 --p2p-encryption require --mining-thread 1
```

Before finality v2, let only one such miner run as long as the miners know each other only through this seed. If the seed is away for more than about 300 blocks (5 hours) while two of them mine, their chains stay apart for good.

## Check

| From outside | Expected |
|---|---|
| `curl http://<host>:7821/tip` | the height; it grows about once a minute while somebody mines |
| `curl http://<host>:7821/status` | `rulesHash` is yours, `p2p.mode` is `require`; about 15 minutes after two probers started, `puan.mesaj` has the seed at 0.6 or more |
| `curl -X POST http://<host>:7821/pay` | 403 |
| ports 7801 and 7811 | no answer |

`python3 ops/testnet/watch.py http://<host>:7821` shows the same as a table. On the host: `docker stats --no-stream`.

## Stop and remove

```
docker stop -t 30 jj-prober jj-seed
docker rm jj-prober jj-seed
docker volume rm jj-prober jj-seed          # the keys too: the seed gets a new identity, and every --peers line changes
docker network rm jj-testnet
docker rmi jj-testnet
```

#!/usr/bin/env python3
"""Reads /status of the given nodes and prints a table and the alarms (docs/TESTNET.md, "Monitoring"). Python 3.8 or newer,
no packages, no outside service, changes nothing.
  python3 ops/testnet/watch.py http://203.0.113.5:7821 http://198.51.100.7:7821      from any machine, over the public ports
  python3 watch.py --data /var/lib/jj-testnet/node http://127.0.0.1:7801            on the server: also disk and memory
Exit code 0: nothing to do. 1: at least one ALARM. 2: no node answered (a node that is still loading its chain counts as an answer)."""
import argparse, json, os, shutil, sys, time, urllib.error, urllib.request

# ---- limits of the alarms. Blocks come every 60 s on average; with a steady hash rate a gap of 15 minutes happens about once in six years
TIP_AGE_WARN, TIP_AGE_ALARM = 15 * 60, 30 * 60          # seconds since the newest block; the node itself warns after 30 minutes
BEHIND_WARN, BEHIND_ALARM = 3, 10                       # blocks below the highest node of the table
GAP_WARN, GAP_ALARM = 30, 360                           # blocks without a new final; 360 is half an epoch, where the node warns too
PEERS_ALARM, PEERS_WARN = 1, 3                          # fewer peers than this
CLOCK_WARN, CLOCK_ALARM = 5, 60                         # seconds; a block more than 180 s ahead is refused
DISK_WARN, DISK_ALARM = 0.25, 0.10                      # free part of the disk
MEMORY_WARN, MEMORY_ALARM = 0.70, 0.85                  # part of MemoryMax in use; the chain is kept in memory, so this grows
SCORE_WARN = 0.70                                       # message score; below 0.6 the node is no finality member
FORK_DEPTH = 6                                          # nodes must have the same block this far below the lowest tip
CGROUP = "/sys/fs/cgroup/system.slice/jj-testnet.service"

def get(url, timeout=10):
    with urllib.request.urlopen(url, timeout=timeout) as r:
        return json.load(r)

def block_at(node, tip, height):
    """hash of the node's block at `height`, walking back from its tip; None if it does not answer"""
    for _ in range(60):
        b = get(f"{node}/block/{tip}")
        if b["yukseklik"] <= height:
            return tip if b["yukseklik"] == height else None
        tip = b["onceki"]
    return None

def look(node, say):
    """one line of the table; say(level, text) for what is wrong"""
    try:
        s = get(node + "/status")
    except urllib.error.HTTPError as e:
        if e.code == 503:
            say("warn", "still loading its chain")
            return {"state": "loading"}
        say("ALARM", f"/status answers {e.code}")
        return None
    except Exception as e:
        say("ALARM", f"no answer ({getattr(e, 'reason', e)})")
        return None
    height, v2 = s["yukseklik"], s.get("finalityV2") or {}
    age = (s["agSaati"] - s["sonZaman"]) / 1000 if s.get("sonZaman") else None
    if age is None: say("warn", "no block yet")
    elif age > TIP_AGE_ALARM: say("ALARM", f"no block for {age / 60:.0f} minutes")
    elif age > TIP_AGE_WARN: say("warn", f"no block for {age / 60:.0f} minutes")
    if v2.get("active"): final, gap = v2["final"]["height"], v2["noFinalityBlocks"]
    else: final = s["kilitYuksekligi"]; gap = height - final
    if gap > GAP_ALARM: say("ALARM", f"no new final block for {gap} blocks")
    elif gap > GAP_WARN: say("warn", f"no new final block for {gap} blocks")
    if v2.get("halted"): say("ALARM", f"HALTED after conflicting finals: {v2['halted']}")
    if v2.get("recovery"): say("ALARM", "the newest final is marked RECOVERY")
    if v2.get("voteQuarantine"): say("ALARM", f"withholds its votes: {json.dumps(v2['voteQuarantine'])}")
    elif v2.get("voteWarning") and not v2["voteWarning"].startswith("finality v2 starts at"): say("warn", v2["voteWarning"])
    for key in ("startWarning", "ignoredBranches", "unverifiedFinals"):
        if v2.get(key): say("ALARM", f"finalityV2.{key}: {json.dumps(v2[key])[:300]}")
    peers = s["esSayisi"]
    if peers < PEERS_ALARM: say("ALARM", "no peers")
    elif peers < PEERS_WARN: say("warn", f"only {peers} peers")
    clock = s["saatFarki"] / 1000                      # what the node corrects its own clock by
    if s.get("clockWarning"): say("ALARM", f"clock: {json.dumps(s['clockWarning'])}")
    elif abs(clock) > CLOCK_ALARM: say("ALARM", f"its clock is off by {clock:.0f} s from its peers")
    elif abs(clock) > CLOCK_WARN: say("warn", f"its clock is off by {clock:.0f} s from its peers")
    if s.get("diskWarnings"): say("ALARM", f"cannot write: {json.dumps(s['diskWarnings'])}")
    for w in s.get("peerWarnings", []): say("warn", f"peers: {w}")
    score = s["puan"].get("mesaj", {}).get(s["adres"])
    if score is not None and score < SCORE_WARN: say("warn", f"message score {score:.2f}; below 0.60 it is no finality member")
    return {"state": "ok", "height": height, "tip": s["tepe"], "age": age, "final": final, "gap": gap, "rule": "v2" if v2.get("active") else "v1", "peers": peers,
            "clock": clock, "version": s.get("version", "?"), "rules": s["rulesHash"], "score": score, "claims": s.get("peerVersionClaims") or {}}

def local(data, say):
    """disk and memory of this machine"""
    try: d = shutil.disk_usage(data)
    except OSError as e: return say("ALARM", f"cannot look at {data}: {e.strerror}")
    free = d.free / d.total
    level = "ALARM" if free < DISK_ALARM else "warn" if free < DISK_WARN else None
    if level: say(level, f"only {free:.0%} of the disk is free ({d.free / 1e9:.1f} GB)")
    line = f"disk: {d.free / 1e9:.1f} GB free of {d.total / 1e9:.1f} GB"
    try: line += f" · chain file: {os.path.getsize(os.path.join(data, 'zincir.jsonl')) / 1e6:.1f} MB"
    except OSError: pass
    try:
        used = next(int(l.split()[1]) for l in open(CGROUP + "/memory.stat") if l.startswith("anon "))
        top = open(CGROUP + "/memory.max").read().strip()
        line += f" · memory: {used / 1e6:.0f} MB"
        if top != "max":
            part = used / int(top)
            line += f" of {int(top) / 1e6:.0f} MB"
            level = "ALARM" if part > MEMORY_ALARM else "warn" if part > MEMORY_WARN else None
            if level: say(level, f"the node uses {part:.0%} of its memory limit")
    except (OSError, StopIteration): pass
    print(line)

def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("nodes", nargs="+", metavar="http://host:port")
    a.add_argument("--data", help="data directory of a node on this machine: checks disk and memory too")
    a.add_argument("--tries", type=int, default=1, help="how often to ask when no node answers, 20 s apart")
    o = a.parse_args()
    nodes = [n.rstrip("/") for n in o.nodes]
    for left in reversed(range(max(1, o.tries))):
        found = []
        rows = {n: look(n, lambda level, text, n=n: found.append((level, n, text))) for n in nodes}
        if any(rows.values()) or not left: break
        time.sleep(20)
    up = {n: r for n, r in rows.items() if r and r["state"] == "ok"}
    print(time.strftime("%Y-%m-%d %H:%M:%S UTC", time.gmtime()))
    width = max(len(n) for n in nodes)
    print(f"{'node':<{width}}  {'height':>7} {'block age':>9} {'final':>7} {'gap':>4} rule {'peers':>5} {'clock s':>7} score version  rules")
    for n, r in rows.items():
        if n not in up: print(f"{n:<{width}}  {'loading' if r else 'NO ANSWER'}"); continue
        print(f"{n:<{width}}  {r['height']:>7} {'-' if r['age'] is None else format(r['age'], '.0f') + ' s':>9} {r['final']:>7} {r['gap']:>4} {r['rule']:<4} {r['peers']:>5} {r['clock']:>7.1f} {'  -  ' if r['score'] is None else format(r['score'], '5.2f')} {r['version']:<8} {r['rules'][:12]}")
    if up:
        top = max(r["height"] for r in up.values())
        for n, r in up.items():
            behind = top - r["height"]
            if behind > BEHIND_ALARM: found.append(("ALARM", n, f"{behind} blocks behind"))
            elif behind > BEHIND_WARN: found.append(("warn", n, f"{behind} blocks behind"))
        if len({r["rules"] for r in up.values()}) > 1: found.append(("ALARM", "network", "the nodes run different rules files: " + ", ".join(sorted({r["rules"][:12] for r in up.values()}))))
        versions = {r["version"] for r in up.values()} | {v or "older or unknown" for r in up.values() for v in r["claims"].values()}
        if len(versions) > 1: found.append(("warn", "network", "versions seen, peers' claims included: " + ", ".join(sorted(versions))))
        # one chain? Every node is asked for its block a few blocks below the lowest tip
        at = min(r["height"] for r in up.values()) - FORK_DEPTH
        if len(up) > 1 and at > 0 and top - at < 60:
            hashes = {}
            for n, r in up.items():
                try: hashes[n] = block_at(n, r["tip"], at)
                except Exception: hashes[n] = None
            if len({h for h in hashes.values() if h}) > 1:
                found.append(("ALARM", "network", f"TWO CHAINS at height {at}: " + ", ".join(f"{n} {(h or '?')[:10]}" for n, h in hashes.items())))
        # a name in /status is only a claim of that node; this table proves nothing about a node of somebody else
    if o.data: local(o.data, lambda level, text: found.append((level, "this machine", text)))
    for level, n, text in sorted(found, key=lambda f: f[0] != "ALARM"): print(f"{level:<5}  {n}: {text}")
    if not found: print("nothing to do")
    return 2 if not any(rows.values()) else 1 if any(f[0] == "ALARM" for f in found) else 0

sys.exit(main())

#!/usr/bin/env bash
# Changes the program or the rules file of a node set up by setup.sh, with a backup before and a way back. Read docs/UPGRADING.md first:
# it says what must be installed in which order. Upgrade one node at a time.
#   update.sh [--dry-run] to --program <jjnet> --sha256 <hash> [--rules <rules.json> --rules-hash <hash>]
#             [--sums <SHA256SUMS> --sig <SHA256SUMS.sig> --signers <release-signers> --signer <name>]
#   update.sh [--dry-run] to --rules <rules.json> --rules-hash <hash>          only the rules
#   update.sh [--dry-run] rollback        back to the program and rules before the last update
# If the node does not come back right after "to", the rollback is done at once.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() { sed -n '2,8p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2; exit 2; }
[ "${1:-}" != --dry-run ] || { DRY=1; shift; echo "DRY RUN: nothing is changed"; }
command=${1:-}; [ -n "$command" ] || usage; shift
need_root; need_tools systemctl curl python3

# The lowest height at or below the tip at which two rules files differ; empty if they are the same up to the tip
differ_in_force() {
  python3 - "$1" "$2" "$3" <<'PY'
import json, sys
a, b, tip = json.load(open(sys.argv[1])), json.load(open(sys.argv[2])), int(sys.argv[3])
def facts(r):
    f = {}
    for k, v in r.items():
        if k.endswith("Height"): f[(v or None, k)] = v
        elif k == "params" or k.endswith("Schedule"):
            for e in v: f[(e["height"], k + json.dumps(e, sort_keys=True))] = e
        elif k == "finalityV2Start": f[(r.get("finalityV2Height"), k)] = v
        else: f[(0, k)] = v
    return {k: v for k, v in f.items() if k[0] is not None}
x, y = facts(a), facts(b)
print(min([k[0] for k in set(x) | set(y) if x.get(k) != y.get(k) and k[0] <= tip], default=""))
PY
}
set_rules() {                               # set_rules <file> <hash>: into the data directory and node.conf
  run install -o "$USER_NAME" -g "$USER_NAME" -m 600 "$1" "$DATA/rules.json"
  [ "$1" = "$ETC/rules.json" ] || run install -o root -g root -m 644 "$1" "$ETC/rules.json"
  run sed -i "s/^RULES_HASH=.*/RULES_HASH=$2/" "$CONF"
}
healthy() {                                 # healthy <rules hash> <least height>
  wait_for_node || return 1
  [ "$DRY" = 0 ] || return 0
  local s; s=$(status_of) || return 1
  note "version $(field version <<<"$s"), height $(field yukseklik <<<"$s"), rules $(field rulesHash <<<"$s")"
  [ "$(field rulesHash <<<"$s")" = "$1" ] && [ "$(field yukseklik <<<"$s")" -ge "$2" ]
}
go_back() {
  local p=$ETC/previous
  if [ -f "$p/program" ]; then switch_program "$(cat "$p/program")" current; fi
  if [ -f "$p/rules.json" ]; then set_rules "$p/rules.json" "$(rules_hash "$p/rules.json")"; fi
  run systemctl restart jj-testnet.service
}

read_conf "$CONF"
[ "$ROLE" = node ] || die "on a prober machine: install the new program with setup.sh's steps by hand; it keeps no chain"
case $command in
to)
  program="" sha="" rules="" hash="" sums="" sig="" signers="" signer=""
  while [ $# -gt 0 ]; do [ $# -ge 2 ] || usage; case $1 in
    --program) program=$2;; --sha256) sha=$2;; --rules) rules=$2;; --rules-hash) hash=$2;; --sums) sums=$2;; --sig) sig=$2;; --signers) signers=$2;; --signer) signer=$2;; *) usage;;
  esac; shift 2; done
  [ -n "$program$rules" ] || usage
  [ -z "$program" ] || [ -n "$sha" ] || usage
  old=$(readlink "$PROGRAMS/current"); old=${old#releases/}

  say "Checks, while the node still runs"
  [ -z "$program" ] || check_program "$program" "$sha" "$sums" "$sig" "$signers" "$signer"
  before=$(status_of) || die "the node does not answer now. Repair that first; an update is not a repair"
  height=$(field yukseklik <<<"$before")
  if [ -n "$rules" ]; then
    [ "$(rules_hash "$rules")" = "$hash" ] || die "$rules has the hash $(rules_hash "$rules"), expected '$hash'"
    h=$(differ_in_force "$DATA/rules.json" "$rules" "$height")
    [ -z "$h" ] || die "the new rules differ from the old ones in something that is in force already (height $h, tip $height; 0: a key without a height). This node would leave its network"
    note "rules file right, and it changes nothing up to the tip at $height"
  fi

  say "What to go back to"
  run install -d -o root -g root -m 755 "$ETC/previous"
  [ "$DRY" = 1 ] || echo "$old" > "$ETC/previous/program"
  run install -o root -g root -m 644 "$DATA/rules.json" "$ETC/previous/rules.json"
  note "program $old"

  say "Stop, back up, change, start"
  [ -z "$program" ] || store_program "$program" "$sha"
  run systemctl stop jj-testnet.service
  if ! run systemctl start jj-testnet-backup.service; then run systemctl start jj-testnet.service; die "no backup, so no update; the old version runs again"; fi
  [ -z "$program" ] || switch_program "$sha" current
  [ -z "$rules" ] || set_rules "$rules" "$hash"
  run systemctl start jj-testnet.service
  if healthy "${hash:-$RULES_HASH}" "$height"; then
    say "Done. Now check as docs/UPGRADING.md says: the commit in the log, peers, and for a member that it votes"
  else
    say "THE NODE DID NOT COME BACK RIGHT: going back"
    journalctl --namespace=jj-testnet -u jj-testnet -n 20 --no-pager || true
    go_back
    healthy "$RULES_HASH" 0 || die "the old version does not answer either. The backup of a minute ago is in $BACKUPS"
    die "the update was undone; the old version runs"
  fi
  ;;
rollback)
  [ $# = 0 ] || usage
  [ -f "$ETC/previous/rules.json" ] || die "there is nothing to go back to"
  say "Rollback"
  height=$(status_of | field yukseklik || true)
  [ -n "$height" ] || height=$(wc -l < "$DATA/zincir.jsonl")
  h=$(differ_in_force "$DATA/rules.json" "$ETC/previous/rules.json" "$height")
  [ -z "$h" ] || die "a rule of the new file is in force since height $h. From there the old rules are another chain: no rollback for one node (docs/UPGRADING.md)"
  run systemctl start jj-testnet-backup.service
  old=$(rules_hash "$ETC/previous/rules.json")
  go_back
  healthy "$old" 0 || die "the node does not answer: journalctl --namespace=jj-testnet -u jj-testnet -n 50"
  say "Done"
  ;;
*) usage;;
esac

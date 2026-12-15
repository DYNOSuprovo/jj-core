#!/usr/bin/env bash
# Cuts the node on this machine off from other nodes, for a planned partition drill (docs/TESTNET.md, "Drills"). Only what the node's
# user sends is dropped; SSH is not touched. The cut ends by itself, also if you lose your connection or forget it.
#   drill.sh [--dry-run] cut <minutes> [<address>,<address>...]     the addresses are still reached: the node's own side
#   drill.sh [--dry-run] end                                        ends the cut now
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() { sed -n '2,5p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2; exit 2; }
[ "${1:-}" != --dry-run ] || { DRY=1; shift; echo "DRY RUN: nothing is changed"; }
need_root; need_tools nft systemd-run
case ${1:-} in
cut)
  [[ ${2:-} =~ ^[1-9][0-9]{0,3}$ ]] || usage
  [[ ${3:-} =~ ^([0-9]+(\.[0-9]+){3}(,[0-9]+(\.[0-9]+){3})*)?$ ]] || usage
  [ "$2" -le 1200 ] || die "at most 1200 minutes (20 hours). Two sides that both finalize and meet again after about a day (W) stay split"
  rules=$(mktemp); trap 'rm -f "$rules"' EXIT
  {
    echo "table inet jj_drill"; echo "delete table inet jj_drill"
    echo "table inet jj_drill {"; echo "  chain out {"
    echo "    type filter hook output priority 1; policy accept;"
    echo "    oif lo accept"
    [ -z "${3:-}" ] || echo "    ip daddr { $3 } accept"
    echo "    meta skuid $USER_NAME drop"
    echo "  }"; echo "}"
  } > "$rules"
  sed 's/^/   | /' "$rules"
  run systemctl stop jj-testnet-drill-end.timer || true
  run systemd-run --quiet --collect --on-active="${2}min" --unit=jj-testnet-drill-end nft delete table inet jj_drill
  run nft -f "$rules"
  note "cut for $2 minutes, from $(date -u '+%Y-%m-%d %H:%M UTC'). Write the time and the height down"
  ;;
end)
  run systemctl stop jj-testnet-drill-end.timer || true
  run nft delete table inet jj_drill
  ;;
*) usage;;
esac

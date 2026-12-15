#!/usr/bin/env bash
# Puts a backup in the place of the node's data directory. The old directory is kept beside it, nothing is deleted.
#   restore.sh [--dry-run] <backup directory>          for example /var/backups/jj-testnet/2027-01-31
# A finality member stays silent for about a day after this (docs/UPGRADING.md, "Restoring a member node"). With a bond at stake do NOT
# restore the identity. Never run the same identity on two machines: is the old one really off?
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[ "${1:-}" != --dry-run ] || { DRY=1; shift; echo "DRY RUN: nothing is changed"; }
[ $# = 1 ] && [ -f "$1/kimlik.json" ] || { echo "usage: restore.sh [--dry-run] <backup directory with kimlik.json>" >&2; exit 2; }
from=$(cd "$1" && pwd)
need_root; read_conf "$CONF"
[ "$ROLE" = node ] || die "this is a prober machine"
aside=$DATA.before-restore-$(date -u +%Y%m%d-%H%M%S)
say "Restore $from"
run systemctl stop jj-testnet-health.timer jj-testnet.service
[ ! -d "$DATA" ] || run mv -T "$DATA" "$aside"
run cp -rT "$from" "$DATA"
run rm -f "$DATA/vote-log-marker.json"
if [ "$(rules_hash "$from/rules.json")" != "$RULES_HASH" ]; then            # a backup from before a change of the rules
  note "the backup has older or other rules than node.conf; the node gets those of node.conf"
  if [ -f "$ETC/rules.json" ] && [ "$(rules_hash "$ETC/rules.json")" = "$RULES_HASH" ]; then run cp "$ETC/rules.json" "$DATA/rules.json"
  else run rm -f "$DATA/rules.json"; note "it fetches them from a peer, by their hash"; fi
fi
run chown -R "$USER_NAME:$USER_NAME" "$DATA"
run chmod -R u=rwX,go= "$DATA"
run systemctl start jj-testnet.service
wait_for_node || die "the node does not answer: journalctl --namespace=jj-testnet -u jj-testnet -n 50. The old directory: $aside"
run systemctl start jj-testnet-health.timer
say "Running. It fetches the missing blocks from its peers. The old directory is $aside; delete it later by hand"

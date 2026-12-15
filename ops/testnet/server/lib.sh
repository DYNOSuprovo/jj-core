# Shared by the scripts in this directory; not a program. Ubuntu 24.04 or newer, Debian 13 or newer (the program needs glibc 2.39).
# Every command that changes something is printed first. With --dry-run it is printed and not run; then no root is needed.
set -euo pipefail

USER_NAME=jj-testnet
PROGRAMS=/opt/jj-testnet                    # releases/<sha256>/jjnet, and the links current and previous; owned by root
ETC=/etc/jj-testnet                         # node.conf, rules.json, firewall.nft; owned by root
DATA=/var/lib/jj-testnet/node               # the node's data directory; only the node's user can read it
BACKUPS=/var/backups/jj-testnet
CONF=$ETC/node.conf
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
DRY=0

say() { printf '\n== %s\n' "$*"; }
note() { printf '   %s\n' "$*"; }
die() { printf 'STOPPED: %s\n' "$*" >&2; exit 1; }
run() {                                     # prints the command, then runs it (not in a dry run)
  printf '   $'; printf ' %q' "$@"; printf '\n'
  [ "$DRY" = 1 ] || "$@"
}
as_user() { run runuser -u "$USER_NAME" -- "$@"; }
need_root() { [ "$DRY" = 1 ] || [ "$(id -u)" = 0 ] || die "run it with sudo, or with --dry-run to see what it would do"; }
need_tools() { local t; for t in "$@"; do command -v "$t" >/dev/null || die "$t is missing on this machine"; done; }

place() {                                   # place <source> <mode> <destination>: copies a file as root, only if it differs
  if cmp -s "$1" "$3" 2>/dev/null; then note "unchanged: $3"; else run install -o root -g root -m "$2" "$1" "$3"; fi
}
conf() { sed -n "s/^$1=//p" "$CONF_READ" | tail -1 | tr -d '\r'; }
is() { [[ $2 =~ ^($3)$ ]] || die "$CONF_READ: $1='$2' is not valid"; }

read_conf() {                               # read_conf <file>: every value is checked before it is used
  CONF_READ=$1
  [ -r "$CONF_READ" ] || die "cannot read $CONF_READ"
  local url='([0-9a-f]{88}@)?http://[A-Za-z0-9.-]+:[0-9]+' ip='[0-9a-fA-F.:]+(/[0-9]+)?'
  ROLE=$(conf ROLE) NETWORK=$(conf NETWORK) RULES_HASH=$(conf RULES_HASH) PUBLIC_HOST=$(conf PUBLIC_HOST) PUBLIC_PORT=$(conf PUBLIC_PORT)
  SSH_PORT=$(conf SSH_PORT) SSH_FROM=$(conf SSH_FROM)
  is ROLE "$ROLE" 'node|prober'
  is SSH_PORT "$SSH_PORT" '[0-9]{1,5}'
  is SSH_FROM "$SSH_FROM" "($ip(,$ip)*)?"
  if [ "$ROLE" = node ]; then
    is NETWORK "$NETWORK" '[a-z0-9-]{1,32}'
    is RULES_HASH "$RULES_HASH" '[0-9a-f]{64}'
    is NODE_NAME "$(conf NODE_NAME)" '[A-Za-z0-9._-]{1,32}'
    is PUBLIC_HOST "$PUBLIC_HOST" '[A-Za-z0-9.-]{1,60}'
    is PUBLIC_PORT "$PUBLIC_PORT" '[0-9]{4,5}'
    { [ "$PUBLIC_PORT" -le 65535 ] && [ "$PUBLIC_PORT" != 7801 ] && [ "$PUBLIC_PORT" != 7811 ]; } || die "PUBLIC_PORT: not 7801 or 7811, they are the node's private ports"
    is PEERS "$(conf PEERS)" "($url(,$url)*)?"
    is SEEDS "$(conf SEEDS)" "(http://[A-Za-z0-9.-]+:[0-9]+(,http://[A-Za-z0-9.-]+:[0-9]+)*)?"
    is MINING_THREADS "$(conf MINING_THREADS)" '[0-9]{1,2}'
    is MINING_RATE "$(conf MINING_RATE)" '[1-9][0-9]{0,5}'
  else
    is PROBE_NODES "$(conf PROBE_NODES)" 'http://[A-Za-z0-9.-]+:[0-9]+(,http://[A-Za-z0-9.-]+:[0-9]+)*'
    is PROBE_INTERVAL "$(conf PROBE_INTERVAL)" '[1-9][0-9]{1,4}'
  fi
}

# the hash of a rules file: SHA-256 of its compact JSON in the order of the file (PROTOCOL.md, "Canonical form and hash")
rules_hash() { python3 -c 'import hashlib,json,sys; print(hashlib.sha256(json.dumps(json.load(open(sys.argv[1], encoding="utf-8")), separators=(",", ":"), ensure_ascii=False).encode()).hexdigest())' "$1"; }

check_program() {                           # check_program <file> <sha256> [<SHA256SUMS> <signature> <release-signers> <name>]
  [ -f "$1" ] || die "no such program file: $1"
  [[ $2 =~ ^[0-9a-f]{64}$ ]] || die "--sha256 needs the 64 characters from a place you trust, not from where the file came"
  local found; found=$(sha256sum < "$1" | cut -d' ' -f1)
  [ "$found" = "$2" ] || die "WRONG CHECKSUM: the file has $found, expected $2. Do not use it"
  note "checksum right: $found"
  if [ -n "${3:-}" ]; then
    ssh-keygen -Y verify -f "$5" -I "$6" -n jj-core-release -s "$4" < "$3" || die "THE SIGNATURE IS NOT GOOD. Not a release"
    grep -q "^$2 " "$3" || die "$3 does not have this checksum"
    note "signature good, and the checksum is in the signed list"
  else
    note "NOT SIGNED: only the checksum you gave was compared (docs/RELEASING.md)"
  fi
}
store_program() {                           # store_program <file> <sha256>: into its own directory; does not switch to it
  run install -d -o root -g root -m 755 "$PROGRAMS" "$PROGRAMS/releases" "$PROGRAMS/releases/$2"
  place "$1" 755 "$PROGRAMS/releases/$2/jjnet"
  as_user "$PROGRAMS/releases/$2/jjnet" --version || die "the program does not run on this machine (too old a system, or another processor?)"
}
switch_program() { run ln -sfnT "releases/$1" "$PROGRAMS/$2.new"; run mv -T "$PROGRAMS/$2.new" "$PROGRAMS/$2"; }          # switch_program <sha256> <link>, in one step

status_of() { curl -fsS -m 10 http://127.0.0.1:7801/status; }
field() { python3 -c 'import json,sys; print(json.load(sys.stdin).get(sys.argv[1], ""))' "$1"; }
wait_for_node() {                           # until the node has read its chain. After an update that is under a minute; a full check (restored or edited file) takes 30 to 60 s per day of chain
  [ "$DRY" = 0 ] || { note "(would wait until the node answers)"; return 0; }
  local code silent=0 n=0
  while :; do
    code=$(curl -s -o /dev/null -m 10 -w '%{http_code}' http://127.0.0.1:7801/status || true)
    case $code in
      200) return 0;;
      503) silent=0; [ $((n % 12)) != 0 ] || note "the node is reading its chain (waiting as long as it does)";;
      *) silent=$((silent + 1)); [ "$silent" -lt 24 ] || return 1;;                                  # two minutes without any answer
    esac
    [ "$(systemctl show -p ExecMainStatus --value jj-testnet)" != 3 ] || return 1                    # 3: it refused its rules or settings
    n=$((n + 1)); sleep 5
  done
}

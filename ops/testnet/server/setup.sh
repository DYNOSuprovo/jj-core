#!/usr/bin/env bash
# Sets up one small Linux machine for the test network. Run it from a copy of the repository on that machine. Can be run again:
# what is right already is left alone. It downloads nothing except missing system packages, and it never starts the node by itself.
#   setup.sh [--dry-run] check   <node.conf>                                            is this machine fit? changes nothing
#   setup.sh [--dry-run] install <node.conf> --program <jjnet> --sha256 <hash> [--rules <rules.json>]
#            [--sums <SHA256SUMS> --sig <SHA256SUMS.sig> --signers <release-signers> --signer <name>]
#   setup.sh [--dry-run] firewall        closes every port except SSH and the node's; undone after 5 minutes unless you keep it
#   setup.sh [--dry-run] firewall-keep   after a second SSH login worked: keeps the firewall, also after a reboot
#   setup.sh [--dry-run] start           starts the node (or prober) now and at every boot, and the daily backup and health check
#   setup.sh status                      what runs, and the last health check
# The order is the order above. Everything: docs/TESTNET.md.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() { sed -n '2,11p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2; exit 2; }
[ "${1:-}" != --dry-run ] || { DRY=1; shift; echo "DRY RUN: nothing is changed"; }
command=${1:-}; [ -n "$command" ] || usage; shift
UNITS=/etc/systemd/system

# Other services on the machine: it must serve the test network and nothing else. Prints "port program" of what listens for the outside
other_listeners() {
  ss -Hltn | awk '{print $4}' | while read -r a; do
    port=${a##*:} host=${a%:*}
    case $host in 127.*|'[::1]'|*%lo) continue;; esac
    [ "$port" = "$SSH_PORT" ] || { [ "$ROLE" = node ] && [ "$port" = "$PUBLIC_PORT" ]; } || echo "$port"
  done | sort -nu
}
check_machine() {
  say "Machine"
  need_tools systemctl ss python3 sha256sum
  case $(uname -m) in x86_64|aarch64) ;; *) die "x86_64 or aarch64 (64-bit ARM) is needed, this is $(uname -m)";; esac
  local mb gb cpus flags others
  mb=$(($(sed -n 's/^MemTotal: *\([0-9]*\) kB/\1/p' /proc/meminfo) / 1024)) gb=$(($(df -Pk /var | awk 'NR==2 {print $4}') / 1048576)) cpus=$(nproc)
  flags="$(grep -m1 -E '^(flags|Features)' /proc/cpuinfo || true) "
  note "memory $mb MB, free disk $gb GB, $cpus processors"
  if [ "$ROLE" = node ]; then
    [ "$mb" -ge 1800 ] || die "a node needs at least 2 GB of memory, 4 GB for more than a few weeks"
    [ "$mb" -ge 3700 ] || note "WARNING: less than 4 GB. The chain is kept in memory; set MemoryMax in the unit lower and watch it"
    [ "$gb" -ge 15 ] || die "at least 15 GB of free disk"
    [ "$cpus" -ge 2 ] || [ "$(conf MINING_THREADS)" = 0 ] || note "WARNING: one processor and mining on: mining and the node share it"
    [[ $flags == *' aes '* ]] || note "WARNING: no AES in the processor flags: RandomX will be several times slower"
  fi
  [ "$(timedatectl show -p NTPSynchronized --value 2>/dev/null || true)" = yes ] || note "WARNING: the clock is not synchronized (timedatectl). Blocks of a node with a wrong clock are refused"
  others=$(other_listeners | tr '\n' ' ')
  if [ -z "$others" ]; then note "nothing else listens for the outside"
  elif [ "$DRY" = 1 ]; then note "WOULD STOP HERE: something else listens on port(s) $others"
  else die "something else listens on port(s) $others. The node gets a machine of its own: use one without other services, or remove them"; fi
}

write_firewall() {                          # the rules as text
  local ssh_from4 ssh_from6
  ssh_from4=$(tr ',' '\n' <<<"$SSH_FROM" | grep -v : | paste -sd, || true) ssh_from6=$(tr ',' '\n' <<<"$SSH_FROM" | grep : | paste -sd, || true)
  echo "# Written by ops/testnet/server/setup.sh from node.conf; change that file and run setup.sh firewall again"
  echo "table inet jj_testnet"
  echo "delete table inet jj_testnet"
  echo "table inet jj_testnet {"
  echo "  # addresses cut off in both directions, by hand: nft add element inet jj_testnet blocked { 203.0.113.9 }"
  echo "  set blocked { type ipv4_addr; flags interval; }"
  echo "  chain input {"
  echo "    type filter hook input priority 0; policy drop;"
  echo "    iif lo accept"
  echo "    ip saddr @blocked drop"
  echo "    ct state established,related accept"
  echo "    ct state invalid drop"
  echo "    ip protocol icmp accept"
  echo "    meta l4proto ipv6-icmp accept"
  echo "    udp sport 67 udp dport 68 accept"
  echo "    ip6 saddr fe80::/10 udp dport 546 accept"
  if [ -z "$SSH_FROM" ]; then echo "    tcp dport $SSH_PORT accept"; fi
  if [ -n "$ssh_from4" ]; then echo "    ip saddr { $ssh_from4 } tcp dport $SSH_PORT accept"; fi
  if [ -n "$ssh_from6" ]; then echo "    ip6 saddr { $ssh_from6 } tcp dport $SSH_PORT accept"; fi
  if [ "$ROLE" = node ]; then echo "    tcp dport $PUBLIC_PORT accept"; fi
  echo "  }"
  echo "  chain forward { type filter hook forward priority 0; policy drop; }"
  echo "  chain output { type filter hook output priority 0; policy accept; ip daddr @blocked drop; }"
  echo "}"
}

case $command in
check)
  [ $# = 1 ] || usage
  read_conf "$1"; note "$1 is valid: ROLE=$ROLE"
  check_machine
  ;;

install)
  [ $# -ge 1 ] || usage
  source_conf=$1 program="" sha="" rules="" sums="" sig="" signers="" signer=""; shift
  while [ $# -gt 0 ]; do [ $# -ge 2 ] || usage; case $1 in
    --program) program=$2;; --sha256) sha=$2;; --rules) rules=$2;; --sums) sums=$2;; --sig) sig=$2;; --signers) signers=$2;; --signer) signer=$2;; *) usage;;
  esac; shift 2; done
  [ -n "$program" ] && [ -n "$sha" ] || usage
  need_root; read_conf "$source_conf"; check_machine

  say "Program"
  check_program "$program" "$sha" "$sums" "$sig" "$signers" "$signer"
  if [ -n "$rules" ]; then
    found=$(rules_hash "$rules")
    [ "$found" = "$RULES_HASH" ] || die "$rules has the hash $found, node.conf says $RULES_HASH"
    note "rules file right: $found"
  elif [ "$ROLE" = node ] && [ -z "$(conf PEERS)" ]; then die "without PEERS the node cannot fetch the rules: give --rules"
  fi

  say "System packages"
  missing=(); for p in curl:curl nft:nftables python3:python3 ssh-keygen:openssh-client; do command -v "${p%%:*}" >/dev/null || missing+=("${p##*:}"); done
  if [ ${#missing[@]} = 0 ]; then note "all there"; else run apt-get update; run apt-get install -y --no-install-recommends "${missing[@]}"; fi

  say "User without a password and without a shell"
  if id "$USER_NAME" >/dev/null 2>&1; then note "there already: $USER_NAME"; else run useradd --system --user-group --home-dir /var/lib/jj-testnet --no-create-home --shell /usr/sbin/nologin "$USER_NAME"; fi

  say "Directories and files"
  run install -d -o root -g root -m 755 "$ETC" "$PROGRAMS" "$PROGRAMS/bin"
  run install -d -o "$USER_NAME" -g "$USER_NAME" -m 700 /var/lib/jj-testnet "$BACKUPS"
  [ "$ROLE" != node ] || run install -d -o "$USER_NAME" -g "$USER_NAME" -m 700 "$DATA"
  place "$source_conf" 644 "$CONF"
  place "$HERE/backup.sh" 755 "$PROGRAMS/bin/backup.sh"
  place "$HERE/../watch.py" 755 "$PROGRAMS/bin/watch.py"
  if [ -n "$rules" ]; then
    place "$rules" 644 "$ETC/rules.json"
    if [ -f "$DATA/rules.json" ] && [ "$(rules_hash "$DATA/rules.json")" != "$RULES_HASH" ]; then die "$DATA has other rules already. For a change of rules use update.sh; for a reset see docs/TESTNET.md"; fi
    [ -f "$DATA/rules.json" ] || run install -o "$USER_NAME" -g "$USER_NAME" -m 600 "$rules" "$DATA/rules.json"
  fi
  store_program "$program" "$sha"
  if [ -L "$PROGRAMS/current" ] && [ "$(readlink "$PROGRAMS/current")" != "releases/$sha" ]; then die "another program is installed: use update.sh, which makes a backup and can go back"; fi
  [ -L "$PROGRAMS/current" ] || switch_program "$sha" current

  say "Services (installed, not started)"
  units=(jj-testnet-firewall.service)
  if [ "$ROLE" = node ]; then units+=(jj-testnet.service jj-testnet-health.service jj-testnet-health.timer jj-testnet-unstick.service jj-testnet-backup.service jj-testnet-backup.timer); else units+=(jj-testnet-prober.service); fi
  for u in "${units[@]}"; do place "$HERE/units/$u" 644 "$UNITS/$u"; done
  place "$HERE/units/journald@jj-testnet.conf" 644 /etc/systemd/journald@jj-testnet.conf
  run systemctl daemon-reload
  if [ "$ROLE" = prober ]; then
    say "Prober key"
    note "made on this machine if it is not there; only the address is shown. It goes into the rules file"
    as_user sh -c 'umask 077; exec "$0" prober --key /var/lib/jj-testnet/deneyici.json --address' "$PROGRAMS/current/jjnet"
  fi
  say "Next: setup.sh firewall"
  ;;

firewall)
  need_root; if [ "$DRY" = 1 ] && [ $# = 1 ]; then read_conf "$1"; else read_conf "$CONF"; fi
  need_tools nft
  say "Firewall: only port $SSH_PORT (SSH)$([ "$ROLE" = node ] && echo " and $PUBLIC_PORT (node)")"
  ss -Hltn | awk '{print $4}' | grep -q ":$SSH_PORT\$" || die "nothing listens on SSH_PORT=$SSH_PORT: this firewall would lock you out. Correct node.conf"
  new=$(mktemp); trap 'rm -f "$new"' EXIT
  write_firewall > "$new"; sed 's/^/   | /' "$new"
  [ "$(id -u)" != 0 ] || nft -c -f "$new" || die "nft does not accept these rules"
  run install -o root -g root -m 644 "$new" "$ETC/firewall.nft"
  run systemctl stop jj-testnet-firewall-undo.timer || true
  run systemd-run --quiet --collect --on-active=5min --unit=jj-testnet-firewall-undo nft delete table inet jj_testnet
  run nft -f "$ETC/firewall.nft"
  note "Active now for 5 minutes. Keep this session open, log in with a SECOND one, then: setup.sh firewall-keep"
  note "If that fails, do nothing: the rules go away by themselves"
  ;;
firewall-keep)
  need_root
  [ "$DRY" = 1 ] || nft list table inet jj_testnet >/dev/null 2>&1 || die "the firewall is not active (5 minutes over?): run setup.sh firewall again"
  run systemctl stop jj-testnet-firewall-undo.timer
  run systemctl enable jj-testnet-firewall.service
  ;;

start)
  need_root; if [ "$DRY" = 1 ] && [ $# = 1 ]; then read_conf "$1"; else read_conf "$CONF"; fi
  [ "$DRY" = 1 ] || systemctl is-enabled -q jj-testnet-firewall.service || die "first the firewall: setup.sh firewall, then firewall-keep"
  if [ "$ROLE" = prober ]; then run systemctl enable --now jj-testnet-prober.service; exit 0; fi
  run systemctl enable --now jj-testnet.service
  wait_for_node || die "the node does not answer. Why: journalctl --namespace=jj-testnet -u jj-testnet -n 50"
  run systemctl enable --now jj-testnet-backup.timer jj-testnet-health.timer
  if [ "$DRY" = 0 ]; then
    status=$(status_of)
    [ "$(field rulesHash <<<"$status")" = "$RULES_HASH" ] || die "the node runs other rules"
    say "Running"
    note "identity  $(field adres <<<"$status")"
    note "peers use $(field adres <<<"$status")@http://$PUBLIC_HOST:$PUBLIC_PORT"
    note "Is the port open from outside? From ANOTHER machine: curl http://$PUBLIC_HOST:$PUBLIC_PORT/tip"
    note "And closed there must be: ports 7801 and 7811"
  fi
  ;;

status)
  [ "$DRY" = 0 ] || exit 0
  systemctl --no-pager --lines=0 status 'jj-testnet*' || true
  [ ! -f "$PROGRAMS/bin/watch.py" ] || [ ! -d "$DATA" ] || python3 "$PROGRAMS/bin/watch.py" http://127.0.0.1:7801 || true
  ;;
*) usage;;
esac

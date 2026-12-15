#!/usr/bin/env bash
# Copies what a node needs to come back into /var/backups/jj-testnet/<date>. Runs as the node's user, once a day, while the node runs.
#   sudo systemctl start jj-testnet-backup      now
#   backup.sh [--dry-run]                       (DATA_DIR and BACKUP_DIR: other directories, for a test)
# Keeps 7 days; the chain itself only in the newest 2, because every peer has it. The same files as the supervisor's backup
# (src/supervisor.rs). vote-log-marker.json is left out on purpose: without it a restored node knows that it may have forgotten votes.
# THE BACKUP HOLDS SECRETS (the node's identity and transport key), and it is on the same disk: copy it to another machine as well.
set -euo pipefail
umask 077
data=${DATA_DIR:-/var/lib/jj-testnet/node} to=${BACKUP_DIR:-/var/backups/jj-testnet}
files=(zincir.jsonl rules.json kilit.json kimlik.json noise-key.json peer-ids.json hizmet.jsonl zarflar.jsonl finality-halt.json oy-kaydi.jsonl)
grows=(zincir.jsonl hizmet.jsonl zarflar.jsonl oy-kaydi.jsonl)

[ -f "$data/kimlik.json" ] || { echo "no node in $data yet, nothing to copy"; exit 0; }
day=$(date -u +%Y-%m-%d) part=$to/.part
need=$(du -sk "$data" | cut -f1) free=$(df -Pk "$to" | awk 'NR==2 {print $4}')
echo "backup of $data to $to/$day: $((need / 1024)) MB, free $((free / 1024)) MB"
[ "$free" -gt $((need + need / 5 + 102400)) ] || { echo "NOT ENOUGH ROOM, no backup made"; exit 1; }
if [ "${1:-}" = --dry-run ]; then printf 'would copy: %s\n' "${files[@]}" "dosya/"; exit 0; fi

rm -rf "$part"; mkdir "$part"
[ ! -d "$data/dosya" ] || cp -r "$data/dosya" "$part/dosya"
for f in "${files[@]}"; do [ ! -f "$data/$f" ] || cp -p "$data/$f" "$part/$f"; done
# the node may be in the middle of a line: cut a half-written last line off the copy
for f in "${grows[@]}"; do
  [ -s "$part/$f" ] || continue
  [ -z "$(tail -c1 "$part/$f")" ] || { echo "$f: half-written last line left out"; truncate -s "-$(tail -n1 "$part/$f" | wc -c)" "$part/$f"; }
done
[ ! -f "$part/zincir.jsonl" ] || echo "blocks in the file: $(wc -l < "$part/zincir.jsonl")"
rm -rf "${to:?}/$day"; mv "$part" "$to/$day"

mapfile -t days < <(find "$to" -mindepth 1 -maxdepth 1 -type d -name '20??-??-??' | sort -r)
for i in "${!days[@]}"; do
  if [ "$i" -ge 7 ]; then echo "removing ${days[$i]}"; rm -rf "${days[$i]}"
  elif [ "$i" -ge 2 ]; then rm -f "${days[$i]}/zincir.jsonl"; fi
done
echo "done: $(du -sh "$to/$day" | cut -f1)"

#!/usr/bin/env bash
# Is third_party/RandomX still the upstream commit that docs/SPECIFICATION.md (4.3) names? The proof of work depends on it, so a change there must never be
# an accident. Downloads that commit from GitHub and compares every file, line ends aside. Needs git and the network; run by CI on every push.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
spec=docs/SPECIFICATION.md
commit=$(sed -n '/^### 4\.3 /,/^### 4\.4 /p' "$spec" | grep -oE '\b[0-9a-f]{40}\b' | sort -u)
[ "$(printf '%s\n' "$commit" | grep -c .)" = 1 ] || { echo "$spec, 4.3: expected exactly one commit, found: $commit"; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git init -q "$work/up"
for try in 1 2 3; do
  git -C "$work/up" fetch -q --depth 1 https://github.com/tevador/RandomX "$commit" && break
  [ "$try" = 3 ] && { echo "RandomX $commit could not be downloaded"; exit 1; }
  sleep 10
done
[ "$(git -C "$work/up" rev-parse FETCH_HEAD)" = "$commit" ] || { echo "another commit arrived"; exit 1; }
# both as they are in git, not as a checkout may have changed them
mkdir "$work/theirs" "$work/ours"
git -C "$work/up" archive FETCH_HEAD | tar -x -C "$work/theirs"
git archive HEAD:third_party/RandomX | tar -x -C "$work/ours"
if diff -r --strip-trailing-cr "$work/theirs" "$work/ours"; then echo "third_party/RandomX is tevador/RandomX $commit"; else echo "third_party/RandomX is NOT tevador/RandomX $commit"; exit 1; fi

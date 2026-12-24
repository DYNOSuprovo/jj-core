#!/usr/bin/env bash
# Builds jjnet the way a release is built, twice, in two different directories with two different cargo homes, and compares the
# SHA-256. Linux x86_64 and aarch64 (bash) and Windows x86_64 (Git Bash, MSVC). What this proves and what not: docs/RELEASING.md.
#   scripts/repro-build.sh [--commit <ref>] [--out <dir>] [--work <dir>] [--jobs <n>]
#     --commit   what to build (default HEAD). An export of that commit is built; local changes are not in it
#     --out      copy the binary and a description of the tools there, if both builds are identical
#     --differ   if the builds are not identical: copy both files, the libraries that differ and a list of the places there
#     --work     where to build (default: a new temporary directory, removed at the end)
#     --working-tree   builds the files as they are here instead (a test of the method; says "no git metadata", cannot be used with --out)
# Exit code 0: identical. 1: different, or a build failed. 2: usage, or not the pinned compiler.
# Windows: started from a Visual Studio command prompt (vcvars64.bat), it takes the tools of that prompt; otherwise cc and rustc choose the newest ones.
# JJ_ANY_COMPILER=1 compares with another compiler than the pinned one (a test of the method; not with --out).
set -euo pipefail
commit=HEAD out="" differ="" work="" jobs="" tree=0
need() { [ $# -ge 2 ] || { echo "$1 needs a value" >&2; exit 2; }; }
while [ $# -gt 0 ]; do case $1 in
  --commit) need "$@"; commit=$2; shift 2;;
  --out) need "$@"; out=$2; shift 2;;
  --differ) need "$@"; differ=$2; shift 2;;
  --work) need "$@"; work=$2; shift 2;;
  --jobs) need "$@"; jobs=$2; shift 2;;
  --working-tree) tree=1; shift;;
  *) echo "unknown option $1" >&2; exit 2;;
esac; done
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
case $(uname -s) in
  Linux)
    case $(uname -m) in x86_64|aarch64) arch=$(uname -m);; *) echo "only x86_64 and aarch64, this is $(uname -m)" >&2; exit 2;; esac
    system=linux exe="" host=$arch-unknown-linux-gnu; native() { printf %s "$1"; };;
  MINGW*|MSYS*) arch=x86_64 system=windows exe=.exe host=x86_64-pc-windows-msvc; native() { cygpath -w "$1"; };;
  *) echo "only Linux and Windows (Git Bash)" >&2; exit 2;;
esac

if [ "$tree" = 1 ]; then
  [ -z "$out" ] || { echo "--out needs a commit, not the working tree" >&2; exit 2; }
  commit=""
else
  commit=$(git -C "$root" rev-parse --verify "$commit^{commit}")
  [ -z "$(git -C "$root" status --porcelain)" ] || echo "note: local changes are not in this build; it is commit $commit"
fi

[ -z "$out" ] || { mkdir -p "$out"; out=$(cd "$out" && pwd); }
[ -z "$differ" ] || { mkdir -p "$differ"; differ=$(cd "$differ" && pwd); }
if [ -n "$work" ]; then mkdir -p "$work"; work=$(cd "$work" && pwd); else work=$(mktemp -d); trap 'rm -rf "$work"' EXIT; fi
a=$work/a b=$work/second-build/with-a-longer-path
rm -rf "$a" "$work/second-build"
export_to() {           # the same bytes on every system: no line-ending conversion
  mkdir -p "$1/src"
  if [ "$tree" = 1 ]; then (cd "$root" && git ls-files -co --exclude-standard -z | while IFS= read -r -d '' f; do [ ! -e "$f" ] || printf '%s\0' "$f"; done | tar --null -T - -cf -) | tar -xf - -C "$1/src"
  else git -C "$root" -c core.autocrlf=false -c core.eol=lf archive "$commit" | tar -xf - -C "$1/src"; fi
}
export_to "$a"; export_to "$b"

cd "$a/src"
pinned=$(sed -n 's/^channel = "\(.*\)"$/\1/p' rust-toolchain.toml)
compiler=$(rustc -vV | tr -d '\r')
if [ "$(sed -n 's/^release: //p' <<<"$compiler")" != "$pinned" ] || [ "$(sed -n 's/^host: //p' <<<"$compiler")" != "$host" ]; then
  echo "this is not the pinned compiler $pinned for $host:"; echo "$compiler"
  [ "${JJ_ANY_COMPILER:-}" = 1 ] && [ -z "$out" ] || exit 2
fi

# Everything the result may depend on is set here; what the caller has in the environment is dropped.
for v in $(compgen -e | grep -E '^(CARGO_(BUILD|PROFILE|TARGET|ENCODED|INCREMENTAL)|RUSTFLAGS|RUSTC_|CFLAGS|CXXFLAGS|CPPFLAGS|LDFLAGS|CC$|CXX$|AR$|CL$|_CL_$|LINK$|_LINK_$|TARGET_|HOST_|OPENSSL_|JJ_BUILD_COMMIT|JJ_PICTURE)' || true); do unset "$v"; done
# one codegen unit: with several, which of them keeps a shared constant depends on which was ready first, and then the linker lays the data out in another order
export CARGO_INCREMENTAL=0 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_STRIP=symbols SOURCE_DATE_EPOCH=0 LC_ALL=C TZ=UTC
[ -z "$commit" ] || export JJ_BUILD_COMMIT=$commit
build() {               # $1: directory with src/   $2: cargo home
  local sep=$'\x1f' flags
  mkdir -p "$2"
  flags="--remap-path-prefix=$(native "$2")=/cargo${sep}--remap-path-prefix=$(native "$1/src")=/jj-core"
  if [ "$system" = windows ]; then
    # /Brepro: the linker writes a hash of the content instead of the time. crt-static: no Visual C++ runtime has to be installed
    flags="$flags${sep}-Clink-arg=/Brepro${sep}-Ctarget-feature=+crt-static"
  fi
  (cd "$1/src" && CARGO_HOME=$(native "$2") CARGO_TARGET_DIR=$(native "$1/src/target") CARGO_ENCODED_RUSTFLAGS=$flags nice -n 19 cargo build --release --locked --bin jjnet ${jobs:+-j "$jobs"})
}
build "$a" "$work/a/cargo-home"
build "$b" "$work/second-build/another-cargo-home"

one=$a/src/target/release/jjnet$exe two=$b/src/target/release/jjnet$exe
h1=$(sha256sum < "$one" | cut -d' ' -f1) h2=$(sha256sum < "$two" | cut -d' ' -f1)
echo "build 1  $h1"; echo "build 2  $h2"
"$one" --version
leaks=0                 # a build directory or user name in the binary: it would differ on the next machine
for s in "$work" "$(native "$work")" "$HOME" "$(native "$HOME")"; do if [ "$s" != / ] && grep -aqF -- "$s" "$one"; then echo "the binary contains the path $s"; leaks=1; fi; done
number() { od -An -v -tu"$3" -j"$2" -N"$3" "$1" | tr -d ' \r\n'; }     # file, place, length
# the sections of a program file: name, first and last byte (counted from 1, as cmp does)
sections() {
  if [ "$system" = linux ]; then readelf -SW "$1" | sed -n 's/^ *\[ *[0-9]*\] *\(\.[^ ]*\) *\([A-Z0-9_]*\) *[0-9a-f]* *\([0-9a-f]*\) *\([0-9a-f]*\) .*/\1 \2 \3 \4/p' | while read -r name type at size; do [ "$type" = NOBITS ] || [ $((16#$size)) = 0 ] || echo "$name $((16#$at + 1)) $((16#$at + 16#$size))"; done
  else
    local pe count table i s
    pe=$(number "$1" 60 4); count=$(number "$1" $((pe + 6)) 2); table=$((pe + 24 + $(number "$1" $((pe + 20)) 2)))
    echo "headers 1 $((table + 40 * count))"
    for ((i = 0; i < count; i++)); do s=$((table + 40 * i)); echo "$(dd if="$1" bs=1 skip=$s count=8 2>/dev/null | tr -d '\0') $(($(number "$1" $((s + 20)) 4) + 1)) $(($(number "$1" $((s + 20)) 4) + $(number "$1" $((s + 16)) 4)))"; done
  fi
}
# Windows: the builds of compiler, assembler and linker that a program was made with; the linker writes them before the PE header, masked
tools_inside() {
  local pe at key words=() i list=""
  pe=$(number "$1" 60 4); read -r -a words <<< "$(od -An -v -tu4 -j128 -N$((pe - 128)) "$1" | tr -s ' \r\n' ' ')"
  for ((at = 0; at < ${#words[@]}; at++)); do [ "${words[at]}" != 1751345490 ] || break; done      # "Rich"
  [ $((at + 1)) -lt ${#words[@]} ] || { echo "?"; return; }
  key=${words[at + 1]}
  for ((i = 4; i < at; i += 2)); do list+="$(((words[i] ^ key) & 65535))"$'\n'; done
  sort -nu <<< "$list" | grep -v '^0*$' | tr '\n' ' ' | sed 's/ $//'
}
places() {              # where two files differ: how many bytes in which section, and the first of them
  awk 'NR == FNR { name[NR] = $1; from[NR] = $2; to[NR] = $3; n = NR; next }
    { s = "outside every section"; for (i = 1; i <= n; i++) if ($1 >= from[i] && $1 <= to[i]) { s = name[i]; break }
      if (!(s in count)) order[++m] = s; if (count[s]++ < 12) first[s] = first[s] sprintf(" %x", $1 - 1) }
    END { for (i = 1; i <= m; i++) printf "  %s: %d bytes, at (hex):%s%s\n", order[i], count[order[i]], first[order[i]], (count[order[i]] > 12 ? " ..." : "") }' <(sections "$1") <( { cmp -l "$1" "$2" || true; } 2>/dev/null)
}
if [ "$h1" != "$h2" ]; then
  echo "NOT IDENTICAL: the two builds differ in $( { cmp -l "$one" "$two" || true; } 2>/dev/null | wc -l) bytes ($(stat -c %s "$one") and $(stat -c %s "$two") long)"
  places "$one" "$two"
  # which library was already different before the linker ran
  libraries() { (cd "$1/src/target/release" && find deps build -type f \( -name '*.rlib' -o -name '*.lib' -o -name '*.a' -o -name '*.o' -o -name '*.obj' \) | sort); }
  while read -r f; do
    [ -f "$b/src/target/release/$f" ] || { echo "  only in build 1: $f"; continue; }
    cmp -s "$a/src/target/release/$f" "$b/src/target/release/$f" && continue
    echo "  differs: $f"
    [ -z "$differ" ] || for n in 1 2; do mkdir -p "$differ/build-$n/$(dirname "$f")"; cp "$([ $n = 1 ] && echo "$a" || echo "$b")/src/target/release/$f" "$differ/build-$n/$f"; done
  done < <(libraries "$a") | tee "$work/libraries.txt"
  [ "$system" = linux ] || echo "  (on Windows the C and C++ objects, and the libraries made of them, always differ: the compiler writes the time and the folder into them, and the linker leaves both out)" | tee -a "$work/libraries.txt"
  if [ -n "$differ" ]; then
    mkdir -p "$differ/build-1" "$differ/build-2"; cp "$one" "$differ/build-1/"; cp "$two" "$differ/build-2/"
    { echo "commit: $commit"; echo "build 1  $h1"; echo "build 2  $h2"; places "$one" "$two"; cat "$work/libraries.txt"; } > "$differ/PLACES.txt"
  fi
  exit 1
fi
[ "$leaks" = 0 ] || exit 1
echo "IDENTICAL on this machine ($system $arch)"

if [ -n "$out" ]; then
  version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
  name=jjnet-$version-$system-$arch
  cp "$one" "$out/$name$exe"
  {   # what the compiler pin does not cover
    echo "commit: $commit"; echo "sha256: $h1"; echo "$compiler"
    if [ "$system" = linux ]; then (. /etc/os-release; echo "system: $PRETTY_NAME"); for t in gcc ld ldd; do "$t" --version | sed -n 1p; done; echo "openssl: $(pkg-config --modversion openssl)"
    else
      echo "msvc builds in the program: $(tools_inside "$one")"       # the folder 14.44.35207 can hold a newer compiler than its name says
      if [ -n "${VCToolsVersion:-}" ]; then echo "msvc tools used: $VCToolsVersion"; echo "windows sdk used: ${WindowsSDKVersion:-?}" | tr -d '\\'
      else
        # cc and rustc choose the newest Visual Studio tools by themselves; these are the ones that were there
        vs="$(cygpath -u "$(printenv 'ProgramFiles(x86)')")/Microsoft Visual Studio/Installer/vswhere.exe"
        "$vs" -latest -products '*' -property installationPath | tr -d '\r' | while read -r p; do ls "$(cygpath -u "$p")/VC/Tools/MSVC" | sed 's/^/msvc tools installed: /'; done
        ls "$(cygpath -u "$(printenv 'ProgramFiles(x86)')")/Windows Kits/10/Lib" | sed 's/^/windows sdk installed: /'
      fi
    fi
  } > "$out/BUILD-INFO-$system-$arch.txt"
  cat "$out/BUILD-INFO-$system-$arch.txt"
fi

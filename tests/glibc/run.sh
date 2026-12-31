#!/bin/sh
# Run every program in this directory on the system's glibc and on flint-glibc, and compare what
# they print. Then list the glibc functions flint-glibc does not have.
#
#   tests/glibc/run.sh LD_FLINT.SO [NAME...]
#
# On an x86-64 Linux machine with glibc and cc. LD_FLINT.SO is what rt/flint-glibc/build.sh makes.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
LD=$(readlink -f "${1:?usage: run.sh LD_FLINT.SO [NAME...]}")
shift
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
[ $# -gt 0 ] || set -- $(cd "$HERE" && ls ./*.c | sed 's|^\./||; s|\.c$||')
bad=0
for name in "$@"; do
    flags="-std=gnu17 -O1 -fno-builtin -w -Wno-deprecated-declarations"
    # shellcheck disable=SC2086
    cc $flags -o "$WORK/real" "$HERE/$name.c" -lm -lresolv 2> "$WORK/cc" || { cat "$WORK/cc"; bad=1; echo "FAIL $name (does not compile)"; continue; }
    # shellcheck disable=SC2086
    cc $flags -o "$WORK/flint" "$HERE/$name.c" -lm -lresolv -Wl,--dynamic-linker="$LD" 2>/dev/null
    (cd "$WORK" && timeout 60 ./real > real.out 2>&1; echo "exit $?" >> real.out)
    (cd "$WORK" && timeout 60 ./flint > flint.out 2>&1; echo "exit $?" >> flint.out)
    if diff -u "$WORK/real.out" "$WORK/flint.out" > "$WORK/diff"; then
        echo "ok   $name ($(wc -l < "$WORK/real.out") lines the same)"
    else
        bad=1
        echo "FAIL $name (- glibc, + Flint)"
        head -60 "$WORK/diff"
        [ -z "${GITHUB_ACTIONS:-}" ] || echo "::error title=glibc $name::$(grep '^[-+]' "$WORK/diff" | head -40 | sed 's/%/%25/g' | tr '\n' '~' | sed 's/~/%0A/g')"
    fi
done
exit $bad

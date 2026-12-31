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
[ $# -gt 0 ] || set -- $(cd "$HERE" && ls ./*.c | sed 's|^\./||; s|\.c$||') math vector
bad=0
for name in "$@"; do
    src=$HERE/$name.c
    compare="diff -a -u"
    if [ "$name" = vector ]; then
        src=$WORK/vector.c
        "$HERE/vector.py" > "$src"
    fi
    if [ "$name" = math ]; then
        src=$WORK/math.c
        "$HERE/mathgen.py" > "$src"
        compare=$HERE/mathcmp.py
    fi
    flags="-std=gnu17 -O1 -fno-builtin -w -Wno-deprecated-declarations"
    # shellcheck disable=SC2086
    cc $flags -o "$WORK/real" "$src" -lm -lmvec -lresolv 2> "$WORK/cc" || {
        cat "$WORK/cc"
        bad=1
        echo "FAIL $name (does not compile)"
        [ -z "${GITHUB_ACTIONS:-}" ] || echo "::error title=glibc $name does not compile::$(grep -E 'error|undefined' "$WORK/cc" | head -12 | tr '\n' '~' | sed 's/~/%0A/g')"
        continue
    }
    # shellcheck disable=SC2086
    cc $flags -o "$WORK/flint" "$src" -lm -lmvec -lresolv -Wl,--dynamic-linker="$LD" 2>/dev/null
    code=0
    (cd "$WORK" && ulimit -v 12000000 && ulimit -f 200000 && timeout -k 5 60 ./real > real.out 2>&1) || code=$?
    echo "exit $code" >> "$WORK/real.out"
    code=0
    (cd "$WORK" && ulimit -v 12000000 && ulimit -f 200000 && timeout -k 5 60 ./flint > flint.out 2>&1) || code=$?
    echo "exit $code" >> "$WORK/flint.out"
    # Two programs that did not run at all would print the same, too.
    if [ "$(wc -l < "$WORK/real.out")" -lt 3 ]; then
        bad=1
        echo "FAIL $name (nothing printed on glibc)"
        echo "::error title=glibc $name::it printed nothing on glibc: $(tail -n 3 "$WORK/real.out" | tr '\n' ' ')"
        continue
    fi
    # Neither endless output nor endless memory may take the machine down: hence the limits.
    # A test that crashes on glibc itself shows nothing.
    case $(tail -n 1 "$WORK/real.out") in
        "exit 1"[23]*)
            bad=1
            echo "::error title=glibc $name::the test itself fails on glibc: $(tail -n 3 "$WORK/real.out" | tr '\n' ' ')"
            ;;
    esac
    if $compare "$WORK/real.out" "$WORK/flint.out" > "$WORK/diff"; then
        echo "ok   $name ($(wc -l < "$WORK/real.out") lines the same)"
    else
        bad=1
        echo "FAIL $name (- glibc, + Flint)"
        head -60 "$WORK/diff"
        # Shown on the run's page, in pieces: one message holds 4 KB.
        [ -z "${GITHUB_ACTIONS:-}" ] || grep -a -v '^ ' "$WORK/diff" | head -400 | cut -c1-250 | split -C 3800 - "$WORK/part."
        for part in "$WORK"/part.*; do
            [ -f "$part" ] || continue
            printf '%s\n' "::error title=glibc $name::$(sed 's/%/%25/g' "$part" | tr '\n' '~' | sed 's/~/%0A/g')"
            rm "$part"
        done
    fi
done
exit $bad

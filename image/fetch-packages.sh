#!/bin/sh
# Fetch the desktop's packages, so that flint-install can set it up without a network:
# image/build-disk.sh puts them on the image, in FLINT/PACKAGES.
#
#   image/fetch-packages.sh [DIR]      (default build/packages)
#
# pkg itself gets them, from the repository in image/etc/flint/pkg.conf, and checks them against its
# signed list. Environment: HOSTBIN, where pkg for this machine is (default target/release).
#
# POSIX sh only.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
DIR=${1:-$ROOT/build/packages}
PKG=${HOSTBIN:-$ROOT/target/release}/pkg
[ -x "$PKG" ] || { echo "missing $PKG (build with: cargo build --release -p flint-pkg)" >&2; exit 1; }

WORK=$(mktemp -d "${TMPDIR:-/tmp}/flint-packages.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
rm -rf "$DIR"
mkdir -p "$DIR"
# Both looks of flint-install's dwm; they replace each other, so each gets a root of its own.
for set in "dwm-1 st-1" "dwm st"; do
    root=$WORK/${set%% *}
    mkdir -p "$root/etc/flint/keys"
    cp "$ROOT/image/etc/flint/pkg.conf" "$root/etc/flint/"
    cp "$ROOT"/image/etc/flint/keys/*.pub "$root/etc/flint/keys/"
    # shellcheck disable=SC2086
    "$PKG" --root "$root" install $set > "$WORK/log" 2>&1 || { cat "$WORK/log" >&2; exit 1; }
    find "$root/var/cache/pkg/remote" -name '*.fpk' -exec cp {} "$DIR/" \;
done
"$PKG" index "$DIR"

#!/bin/sh
# Build linux-gravel, Flint's own kernel: the source as kernel.org publishes it, the patches in
# patches/ (Flint's own, if any) and Flint's own settings. Nothing else goes in.
#
#   kernels/gravel/build.sh WORKDIR OUTDIR [config]
#
# OUTDIR gets boot/vmlinuz-VERSION and lib/modules/VERSION, the layout image/build-disk.sh and
# flint-packages' ports/kernels/build.sh take. With `config` it stops after making .config.
#
# Environment: MARCH, the processors it is for (default x86-64: every 64-bit PC; x86-64-v3 is for
# those since about 2013); LLVM, which Clang ("1", or a suffix such as "-18").
#
# Needs a Linux host: clang, lld, llvm, make, flex, bison, bc, perl, python3, libelf, openssl,
# zstd, cpio, curl.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=${1:?usage: build.sh WORKDIR OUTDIR [config]}
OUT=${2:?usage: build.sh WORKDIR OUTDIR [config]}
VERSION=$(sed -n 's/^version //p' "$HERE/version")
SHA256=$(sed -n 's/^sha256 //p' "$HERE/version")
RELEASE=$(sed -n 's/^release //p' "$HERE/version")
MARCH=${MARCH:-x86-64}

mkdir -p "$WORK" "$OUT"
WORK=$(cd "$WORK" && pwd)
OUT=$(cd "$OUT" && pwd)
SRC=$WORK/linux-$VERSION
TAR=$SRC.tar.xz
[ -f "$TAR" ] || curl -fsSL --retry 3 -o "$TAR" "https://cdn.kernel.org/pub/linux/kernel/v${VERSION%%.*}.x/linux-$VERSION.tar.xz"
echo "$SHA256  $TAR" | sha256sum -c -
rm -rf "$SRC"
tar -xf "$TAR" -C "$WORK"
cd "$SRC"
for p in "$HERE"/patches/*.patch; do
    [ -f "$p" ] || continue
    echo "patch ${p##*/}"
    patch -p1 --batch -N -s < "$p"
done
case $MARCH in x86-64) tag=gravel ;; *) tag=gravel-${MARCH#x86-64-} ;; esac
echo "-$tag$RELEASE" > localversion.10-gravel

export KBUILD_BUILD_USER=flint KBUILD_BUILD_HOST=flint
make_() { make LLVM="${LLVM:-1}" KCFLAGS="-march=$MARCH -mtune=generic" -j"$(nproc)" "$@"; }

python3 "$HERE/drivers.py" . "$HERE/../../image/drivers.conf" > "$WORK/drivers.config"
make_ x86_64_defconfig > /dev/null
sed -i 's/^CONFIG_LOCALVERSION=.*/CONFIG_LOCALVERSION=""/' .config
# Some settings only become possible once others are on: go over them until nothing changes.
for round in 1 2 3 4; do
    cp .config "$WORK/before"
    scripts/kconfig/merge_config.sh -m .config "$WORK/drivers.config" "$HERE/gravel.config" > /dev/null
    make_ olddefconfig > /dev/null
    cmp -s .config "$WORK/before" && break
done
# A setting can vanish quietly when something it depends on changes: say so.
bad=0
while read -r line; do
    case $line in
        CONFIG_*) grep -qxF "$line" .config || { echo "not in the final config: $line ($(grep "${line%%=*}[= ]" .config || echo 'no such setting'))" >&2; bad=1; } ;;
        '# CONFIG_'*' is not set') name=${line#\# }; name=${name%% *}
            ! grep -q "^$name=" .config || { echo "still on: $(grep "^$name=" .config)" >&2; bad=1; } ;;
    esac
done < "$HERE/gravel.config"
KVER=$(make_ -s kernelrelease)
echo "$KVER: $(grep -c '=y' .config) built in, $(grep -c '=m' .config) modules; $(grep -c . "$WORK/drivers.config") drivers asked for, not possible here: $(while read -r l; do grep -q "^${l%%=*}=" .config || echo x; done < "$WORK/drivers.config" | wc -l)"
[ "$bad" = 0 ] || exit 1
[ "${3:-}" != config ] || exit 0

# -k: go on after an error, so that one run shows all of them.
make_ -k bzImage modules
make_ INSTALL_MOD_PATH="$OUT" INSTALL_MOD_STRIP=1 modules_install > /dev/null
rm -f "$OUT/lib/modules/$KVER/build"
mkdir -p "$OUT/boot"
cp "$(make_ -s image_name)" "$OUT/boot/vmlinuz-$KVER"
cp .config "$OUT/boot/config-$KVER"
echo "built $KVER in $OUT"

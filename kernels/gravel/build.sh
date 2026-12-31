#!/bin/sh
# Build linux-gravel: the newest long-term Linux kernel with Zen's desktop tuning, compiled by
# Clang with link-time optimization for x86-64-v3 CPUs (Intel Haswell, AMD Excavator/Zen and
# newer), without debugging code.
#
#   kernels/gravel/build.sh WORKDIR OUTDIR [config]
#
# OUTDIR gets boot/vmlinuz-VERSION and lib/modules/VERSION, which flint-packages'
# ports/kernels/build.sh takes with SRC=OUTDIR. With `config` it stops after making .config.
#
# Needs a Linux host: clang, lld, llvm, make, flex, bison, bc, perl, libelf, openssl, zstd,
# rsync, cpio, curl. LLVM picks the version ("1", or a suffix such as "-18").
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=${1:?usage: build.sh WORKDIR OUTDIR [config]}
OUT=${2:?usage: build.sh WORKDIR OUTDIR [config]}
VERSION=6.18.71
SHA256=d11c81147c62c5e79497a5b21c53e157cc76ffca768b677f52d8433664896536
RELEASE=1

mkdir -p "$WORK" "$OUT"
WORK=$(cd "$WORK" && pwd)
OUT=$(cd "$OUT" && pwd)
SRC=$WORK/linux-$VERSION
TAR=$SRC.tar.xz
[ -f "$TAR" ] || curl -fsSL -o "$TAR" "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz"
echo "$SHA256  $TAR" | sha256sum -c -
rm -rf "$SRC"
tar -xf "$TAR" -C "$WORK"
cd "$SRC"
for p in "$HERE"/patches/*.patch; do
    echo "patch ${p##*/}"
    patch -p1 --batch -N -s < "$p"
done
echo "-gravel$RELEASE" > localversion.10-gravel

export KBUILD_BUILD_USER=flint KBUILD_BUILD_HOST=flint
make_() { make LLVM="${LLVM:-1}" KCFLAGS="-march=x86-64-v3 -mtune=generic" -j"$(nproc)" "$@"; }

cp "$HERE/config.base" .config
sed 's/^CONFIG_LOCALVERSION=.*/CONFIG_LOCALVERSION=""/' -i .config
scripts/kconfig/merge_config.sh -m .config "$HERE/gravel.config" > /dev/null
make_ olddefconfig
# A setting can vanish quietly when something it depends on changes: say so.
bad=0
while read -r line; do
    case $line in
        CONFIG_*) grep -qxF "$line" .config || { echo "not in the final config: $line" >&2; bad=1; } ;;
        '# CONFIG_'*' is not set') name=${line#\# }; name=${name%% *}
            ! grep -q "^$name=" .config || { echo "still on: $(grep "^$name=" .config)" >&2; bad=1; } ;;
    esac
done < "$HERE/gravel.config"
[ "$bad" = 0 ] || exit 1
KVER=$(make_ -s kernelrelease)
echo "$KVER: $(grep -c '=y' .config) built in, $(grep -c '=m' .config) modules"
[ "${3:-}" != config ] || exit 0

# -k: go on after an error, so that one run shows all of them.
make_ -k bzImage modules
make_ INSTALL_MOD_PATH="$OUT" INSTALL_MOD_STRIP=1 modules_install > /dev/null
rm -f "$OUT/lib/modules/$KVER/build"
mkdir -p "$OUT/boot"
cp "$(make_ -s image_name)" "$OUT/boot/vmlinuz-$KVER"
cp .config "$OUT/boot/config-$KVER"
echo "built $KVER in $OUT"

#!/bin/sh
# Put an image on a virtual USB stick with the real Ventoy, boot it from there twice, and
# check that a file survives (persistent images) or does not (live ones).
#
#   tests/qemu/ventoy.sh IMAGE found|gone [SCREENSHOT.ppm]
#
# Needs root for loop devices (uses sudo), curl, dosfstools, parted, and what liveboot.py needs.
set -eu
IMAGE=${1:?usage: ventoy.sh IMAGE found|gone}
AFTER=${2:?usage: ventoy.sh IMAGE found|gone}
HERE=$(cd "$(dirname "$0")" && pwd)
VERSION=1.1.19
SHA256=7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9
CACHE=${CACHE:-/tmp/ventoy-test}
[ "$AFTER" = found ] && ENTRY=4 || ENTRY=3   # the serial port entry in boot.cfg / boot-live.cfg

mkdir -p "$CACHE"
TAR=$CACHE/ventoy-$VERSION-linux.tar.gz
[ -f "$TAR" ] || curl -fsSL -o "$TAR" "https://github.com/ventoy/Ventoy/releases/download/v$VERSION/ventoy-$VERSION-linux.tar.gz"
echo "$SHA256  $TAR" | sha256sum -c -
tar -xf "$TAR" -C "$CACHE"

STICK=$CACHE/stick.img
MNT=$CACHE/mnt
rm -f "$STICK"
truncate -s 6G "$STICK"
LOOP=$(sudo losetup -fP --show "$STICK")
trap 'sudo umount "$MNT" 2>/dev/null || true; sudo losetup -d "$LOOP" 2>/dev/null || true; rm -f "$STICK"' EXIT
(cd "$CACHE/ventoy-$VERSION" && printf 'y\ny\n' | sudo sh Ventoy2Disk.sh -I -g "$LOOP") > "$CACHE/install.log" 2>&1 || { cat "$CACHE/install.log"; exit 1; }
sudo partprobe "$LOOP" || true
# Ventoy's own exFAT needs a kernel module that test machines often lack; it also reads FAT32.
sudo mkfs.vfat -F 32 -n Ventoy "${LOOP}p1" > /dev/null
mkdir -p "$MNT"
sudo mount "${LOOP}p1" "$MNT"
NAME=$(basename "$IMAGE")
# Two halves with something in between, so the file is in pieces like on a well-used stick.
sudo dd if="$IMAGE" of="$MNT/$NAME" bs=1M count=100 status=none
sudo dd if=/dev/zero of="$MNT/other" bs=1M count=8 status=none
sudo dd if="$IMAGE" of="$MNT/$NAME" bs=1M skip=100 seek=100 conv=notrunc status=none
sudo mkdir "$MNT/ventoy"
printf '{"control":[{"VTOY_DEFAULT_IMAGE":"/%s"},{"VTOY_MENU_TIMEOUT":"2"},{"VTOY_SECONDARY_BOOT_MENU":"0"}]}\n' "$NAME" |
    sudo tee "$MNT/ventoy/ventoy.json" > /dev/null
cmp "$IMAGE" "$MNT/$NAME"
sudo umount "$MNT"
sudo losetup -d "$LOOP"

echo "== $NAME on Ventoy, first boot"
"$HERE/liveboot.py" "$STICK" ${3:+"$3"} --usb --keep --ventoy --entry $ENTRY --mark write
echo "== $NAME on Ventoy, second boot"
"$HERE/liveboot.py" "$STICK" ${3:+"$3"} --usb --keep --ventoy --entry $ENTRY --mark "$AFTER"

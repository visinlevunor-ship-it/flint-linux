#!/bin/sh
# Build a bootable Flint disk image for USB sticks and disks (any x86-64 UEFI PC).
#
#   image/build-disk.sh [OUTPUT]                  (default target/flint.img)
#   image/build-disk.sh --live [OUTPUT]           (default target/flint-live.img; or LIVE=1)
#
# A live image keeps nothing: it is only as big as its files, has no data partition (and
# never makes one), and every boot menu entry boots with flint.live=1, so the stick is
# mounted read-only and everything written stays in RAM until the next reboot. Next to it,
# a hybrid ISO (OUTPUT with .iso instead of .img) is made when xorriso is installed: write
# it to a USB stick or attach it to a VM as a disk.
#
#   image/build-disk.sh --persistent [OUTPUT]     (default target/flint-persistent.img)
#
# Like the normal image, with SPACE MiB of empty room at the end, and an ISO of the same. From
# a Ventoy stick, Flint keeps your files in that room, inside the image file; written to a
# stick of its own it uses the rest of the stick, as always.
#
# Then write it to a USB stick (this erases the stick):
#   FreeBSD:  dd if=target/flint.img of=/dev/da0 bs=1m conv=sync
#   Linux:    dd if=target/flint.img of=/dev/sdX bs=1M conv=fsync
#
# Environment:
#   LINUX     unpacked kernel + firmware from image/fetch-kernel.sh   (default build/linux)
#   BASE      a Flint root filesystem image to use instead of building one; by default
#             target/flint-base-pc.img is (re)built with the bare-metal services and boot
#             tasks
#   PACKAGES  the desktop's packages for flint-install, from image/fetch-packages.sh; left out if
#             they are not there                                      (default build/packages)
#   BOOTEFI   the bootloader     (default boot/target/x86_64-unknown-uefi/release/flint-boot.efi)
#   BOOTCFG   boot menu file     (default image/boot.cfg)
#   DRIVERS   driver selection   (default image/drivers.conf)
#   SIZE      image size in MiB  (default 512; the free space holds saved settings; a live
#             image is sized to fit its files)
#   SPACE     room for your files in a persistent image, in MiB (default 2048)
#   BOOTCFG_LIVE  boot menu of the live image (default image/boot-live.cfg)
#   HOSTBIN   flint-mkimage for this machine                         (default target/release)
#
# POSIX sh only: runs on FreeBSD and Linux hosts.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
LIVE=${LIVE:-0}
PERSISTENT=0
case "${1:-}" in
    --live) LIVE=1; shift ;;
    --persistent) PERSISTENT=1; LIVE=0; shift ;;
esac
case $LIVE in 0|1) ;; *) echo "LIVE must be 0 or 1" >&2; exit 2 ;; esac
if [ "$LIVE" = 1 ]; then
    OUT=${1:-$ROOT/target/flint-live.img}
elif [ "$PERSISTENT" = 1 ]; then
    OUT=${1:-$ROOT/target/flint-persistent.img}
else
    OUT=${1:-$ROOT/target/flint.img}
fi
LINUX=${LINUX:-$ROOT/build/linux}
BASE=${BASE:-}
PACKAGES=${PACKAGES:-$ROOT/build/packages}
BOOTEFI=${BOOTEFI:-$ROOT/boot/target/x86_64-unknown-uefi/release/flint-boot.efi}
BOOTCFG=${BOOTCFG:-$ROOT/image/boot.cfg}
DRIVERS=${DRIVERS:-$ROOT/image/drivers.conf}
SIZE=${SIZE:-}
SPACE=${SPACE:-2048}
BOOTCFG_LIVE=${BOOTCFG_LIVE:-$ROOT/image/boot-live.cfg}
HOSTBIN=${HOSTBIN:-$ROOT/target/release}
MKIMAGE="$HOSTBIN/flint-mkimage"

[ -x "$MKIMAGE" ] || { echo "missing $MKIMAGE (build with: cargo build --release -p flint-mkimage)" >&2; exit 1; }
[ -f "$BOOTEFI" ] || { echo "missing $BOOTEFI (build with: cd boot && cargo build --release --target x86_64-unknown-uefi)" >&2; exit 1; }
KERNEL=$(ls "$LINUX"/kernel/boot/vmlinuz-* 2>/dev/null | head -n 1)
[ -n "$KERNEL" ] || { echo "no kernel in $LINUX/kernel/boot (run image/fetch-kernel.sh first)" >&2; exit 1; }
[ -d "$LINUX/firmware/lib/firmware" ] || { echo "no firmware in $LINUX/firmware/lib/firmware (run image/fetch-kernel.sh first)" >&2; exit 1; }

if [ -z "$BASE" ]; then
    BASE=$ROOT/target/flint-base-pc.img
    echo "building the root filesystem ($BASE)"
    SERVICES=$ROOT/image/etc/flint/services BOOT=$ROOT/image/etc/flint/boot \
        "$ROOT/image/build-initramfs.sh" "$BASE"
fi
[ -f "$BASE" ] || { echo "missing $BASE" >&2; exit 1; }

STAGE=$(mktemp -d "${TMPDIR:-/tmp}/flint-disk.XXXXXX")
trap 'rm -rf "$STAGE" "$STAGE.esp" "$STAGE.iso"' EXIT
mkdir -p "$STAGE/EFI/BOOT" "$STAGE/FLINT"
cp "$BOOTEFI" "$STAGE/EFI/BOOT/BOOTX64.EFI"
cp "$KERNEL" "$STAGE/FLINT/KERNEL"
echo "${KERNEL##*/vmlinuz-}" > "$STAGE/FLINT/RELEASE"
cp "$BASE" "$STAGE/FLINT/BASE.IMG"
if [ -f "$PACKAGES/INDEX" ]; then
    mkdir "$STAGE/FLINT/PACKAGES"
    cp "$PACKAGES"/INDEX "$PACKAGES"/*.fpk "$STAGE/FLINT/PACKAGES/"
else
    echo "note: no packages at $PACKAGES; flint-install needs a network for the desktop (get them with: image/fetch-packages.sh)" >&2
fi
if [ "$LIVE" = 1 ]; then
    cp "$BOOTCFG_LIVE" "$STAGE/FLINT/BOOT.CFG"
    # flint-install puts this one on the disk it installs to, instead of the live menu.
    cp "$BOOTCFG" "$STAGE/FLINT/INSTALL.CFG"
else
    cp "$BOOTCFG" "$STAGE/FLINT/BOOT.CFG"
fi
# Drivers: the early ones in RAM (EARLY.IMG), all of them as files on the partition.
"$MKIMAGE" drivers "$DRIVERS" "$LINUX/kernel" "$LINUX/firmware/lib/firmware" \
    "$STAGE/FLINT/EARLY.IMG" "$STAGE/FLINT/DRIVERS"
if [ -z "$SIZE" ]; then
    if [ "$LIVE" = 1 ]; then
        # The files, plus a tenth for FAT and slack, plus 16 MiB for the partition table and
        # alignment, rounded up to 8 MiB; FAT32 needs at least 64 MiB here.
        used=$(du -sk "$STAGE" | cut -f1)
        SIZE=$(( (used / 1024 * 11 / 10 + 16 + 7) / 8 * 8 ))
        [ "$SIZE" -ge 64 ] || SIZE=64
    else
        SIZE=512
    fi
fi
mkdir -p "$(dirname "$OUT")"
"$MKIMAGE" disk "$OUT" "$SIZE" "$STAGE"
# Room at the end, without a partition: the first boot makes one there. The backup partition
# table is then not at the end of the file, which is normal for an image on a bigger disk.
grow() {
    [ "$PERSISTENT" = 0 ] || dd if=/dev/null of="$1" bs=1048576 seek="$(($(wc -c < "$1") / 1048576 + 1 + SPACE))" 2>/dev/null
}
[ "$LIVE$PERSISTENT" != 00 ] || exit 0

# The hybrid ISO: an ISO 9660 file system for optical drives and VMs, and the EFI
# partition of the image appended as a GPT partition, which is what UEFI boots, from a USB
# stick or a VM disk. flint-boot finds the partition through its GPT GUID as usual.
ISO=${OUT%.img}.iso
[ "$ISO" != "$OUT" ] || ISO=$OUT.iso
if ! command -v xorriso >/dev/null 2>&1; then
    grow "$OUT"
    echo "xorriso is not installed: made $OUT only, no $ISO" >&2
    exit 0
fi
# The EFI partition starts at 1 MiB and ends 1 MiB before the end of the image (flint-mkimage
# aligns it to 1 MiB below the backup partition table).
dd if="$OUT" of="$STAGE.esp" bs=1048576 skip=1 count=$((SIZE - 2)) 2>/dev/null
mkdir -p "$STAGE.iso"
if [ "$LIVE" = 1 ]; then
    KIND=FLINT_LIVE
    KEEPS="Nothing is saved: everything you change is gone
after a reboot."
else
    KIND=FLINT
    KEEPS="Your files and settings are kept."
fi
cat > "$STAGE.iso/README.TXT" <<README
Flint Linux. Copy the .iso to a Ventoy stick, write all of it to a USB stick, or attach it to
a virtual machine as a disk, and boot with UEFI. $KEEPS
README
# Tells Ventoy that Flint finds its image by itself (crates/flint-dev/src/ventoy.rs).
echo "Flint Linux" > "$STAGE.iso/ventoy.dat"
rm -f "$ISO"
xorriso -as mkisofs -iso-level 3 -full-iso9660-filenames -joliet -rational-rock \
    -volid "$KIND" \
    -append_partition 2 C12A7328-F81F-11D2-BA4B-00A0C93EC93B "$STAGE.esp" \
    -appended_part_as_gpt \
    -e --interval:appended_partition_2:all:: -no-emul-boot \
    -output "$ISO" "$STAGE.iso"
# xorriso leaves the EFI partition out of the volume's size. Firmware that sees the ISO as a CD
# (which is how Ventoy shows it) takes "from the partition to the end of the volume" as the
# partition's size, and finds nothing. The size is there twice: little-endian, then big-endian.
byte() { printf "\\$(printf %03o "$(($1 & 255))")"; }
blocks=$(($(wc -c < "$ISO") / 2048))
{
    for shift in 0 8 16 24 24 16 8 0; do byte $((blocks >> shift)); done
} | dd of="$ISO" bs=1 seek=$((32768 + 80)) conv=notrunc 2>/dev/null
rm -rf "$STAGE.esp" "$STAGE.iso"
grow "$OUT"
grow "$ISO"
echo "$ISO: hybrid ISO (UEFI, from Ventoy, a USB stick or a VM disk)"

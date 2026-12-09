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
# Then write it to a USB stick (this erases the stick):
#   FreeBSD:  dd if=target/flint.img of=/dev/da0 bs=1m conv=sync
#   Linux:    dd if=target/flint.img of=/dev/sdX bs=1M conv=fsync
#
# Environment:
#   LINUX     unpacked kernel + firmware from image/fetch-kernel.sh   (default build/linux)
#   BASE      a Flint root filesystem image to use instead of building one; by default
#             target/flint-base-pc.img is (re)built with the bare-metal services and boot
#             tasks
#   BOOTEFI   the bootloader     (default boot/target/x86_64-unknown-uefi/release/flint-boot.efi)
#   BOOTCFG   boot menu file     (default image/boot.cfg)
#   DRIVERS   driver selection   (default image/drivers.conf)
#   SIZE      image size in MiB  (default 512; the free space holds saved settings; a live
#             image is sized to fit its files)
#   BOOTCFG_LIVE  boot menu of the live image (default image/boot-live.cfg)
#   HOSTBIN   flint-mkimage for this machine                         (default target/release)
#
# POSIX sh only: runs on FreeBSD and Linux hosts.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
LIVE=${LIVE:-0}
if [ "${1:-}" = "--live" ]; then
    LIVE=1
    shift
fi
case $LIVE in 0|1) ;; *) echo "LIVE must be 0 or 1" >&2; exit 2 ;; esac
if [ "$LIVE" = 1 ]; then
    OUT=${1:-$ROOT/target/flint-live.img}
else
    OUT=${1:-$ROOT/target/flint.img}
fi
LINUX=${LINUX:-$ROOT/build/linux}
BASE=${BASE:-}
BOOTEFI=${BOOTEFI:-$ROOT/boot/target/x86_64-unknown-uefi/release/flint-boot.efi}
BOOTCFG=${BOOTCFG:-$ROOT/image/boot.cfg}
DRIVERS=${DRIVERS:-$ROOT/image/drivers.conf}
SIZE=${SIZE:-}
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
[ "$LIVE" = 1 ] || exit 0

# The hybrid ISO: an ISO 9660 file system for optical drives and VMs, and the EFI
# partition of the image appended as a GPT partition, which is what UEFI boots, from a USB
# stick or a VM disk. flint-boot finds the partition through its GPT GUID as usual.
ISO=${OUT%.img}.iso
[ "$ISO" != "$OUT" ] || ISO=$OUT.iso
if ! command -v xorriso >/dev/null 2>&1; then
    echo "xorriso is not installed: made $OUT only, no $ISO" >&2
    exit 0
fi
# The EFI partition starts at 1 MiB and ends 1 MiB before the end of the image (flint-mkimage
# aligns it to 1 MiB below the backup partition table).
dd if="$OUT" of="$STAGE.esp" bs=1048576 skip=1 count=$((SIZE - 2)) 2>/dev/null
mkdir -p "$STAGE.iso"
cat > "$STAGE.iso/README.TXT" <<'README'
Flint Linux Live. Boot this with UEFI from a USB stick (write the whole .iso to it) or
attach it to a virtual machine as a disk. Nothing is saved: everything you change is gone
after a reboot.
README
rm -f "$ISO"
xorriso -as mkisofs -iso-level 3 -full-iso9660-filenames -joliet -rational-rock \
    -volid FLINT_LIVE \
    -append_partition 2 C12A7328-F81F-11D2-BA4B-00A0C93EC93B "$STAGE.esp" \
    -appended_part_as_gpt \
    -e --interval:appended_partition_2:all:: -no-emul-boot \
    -output "$ISO" "$STAGE.iso"
rm -rf "$STAGE.esp" "$STAGE.iso"
echo "$ISO: hybrid ISO (UEFI, from a USB stick or a VM disk)"

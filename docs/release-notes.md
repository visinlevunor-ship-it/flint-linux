# Flint Linux 1.1

First ready-made images of Flint, so you no longer have to build it to try it.

Flint is a Linux distro whose bootloader, C library, init, shell, core tools, networking, TLS and package manager are written from scratch in Rust. The kernel is Linux.

**Early development: try it on a spare USB stick or in a VM, not on a machine you depend on.**

## Try it

You need a 64-bit UEFI PC with Secure Boot turned off. Writing the image erases the USB stick.

```sh
gunzip flint-1.1-live.img.gz
sudo dd if=flint-1.1-live.img of=/dev/sdX bs=1M conv=fsync   # check the device name first
```

Or in QEMU:

```sh
qemu-system-x86_64 -m 1G -machine q35 -bios /path/to/OVMF.fd -drive file=flint-1.1-live.img,format=raw
```

Log in as `root` with the password `flint`. This password is public: change it with `flint-setup` before putting an installed system on a network.

The live image keeps nothing after a reboot. `flint-install` installs Flint to a disk.

Check your download against `SHA256SUMS`.

## Third-party parts

Flint's own code is MIT. The image also contains Ubuntu's build of the Linux kernel (`7.0.0-42.42~24.04.1`, GPL-2.0) and device firmware under its vendors' licenses. Kernel source: https://launchpad.net/ubuntu/+source/linux-hwe-7.0

## Known gaps

No Secure Boot, WPA3-only or enterprise Wi-Fi, or IPv6 address setup yet. NVIDIA cards get a basic framebuffer. Reports from real hardware are very welcome in Issues.

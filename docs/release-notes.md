# Flint Linux 1.2

The first major release. Images that boot from Ventoy, real Wi-Fi support, sound, and a C library that answers for every function of glibc.

Flint is a Linux distro whose bootloader, C library, init, shell, core tools, networking, TLS and package manager are written from scratch in Rust. The kernel is Linux, for now in Ubuntu's build.

**Early development: try it on a spare USB stick or in a VM, not on a machine you depend on.**

## Which file

| File | What it is |
|---|---|
| `flint-1.2-live.iso`, `.img` | Saves nothing. To look around, or to run `flint-install`. |
| `flint-1.2-persistent.iso.zip`, `.img.zip` | Keeps your files, settings and packages. Unzip it first. |

Copy any of them onto a [Ventoy](https://www.ventoy.net) stick and pick it from the menu, or write one to a stick of its own, which **erases that stick**:

```sh
sudo dd if=flint-1.2-live.img of=/dev/sdX bs=1M conv=fsync   # check the device name first
```

Or in QEMU:

```sh
qemu-system-x86_64 -m 1G -machine q35 -bios /path/to/OVMF.fd -drive file=flint-1.2-live.img,format=raw
```

You need a 64-bit UEFI PC with Secure Boot turned off. Log in as `root` with the password `flint`. This password is public: change it with `flint-setup` before putting an installed system on a network. Check your download against `SHA256SUMS`.

## New

- **Ventoy.** Live and persistent images, each as `.iso` and `.img`.
- **It starts in about 1.5 seconds**, from the kernel's start to the login prompt (in QEMU; the firmware and the boot menu come before that). The first start of a persistent image takes a few seconds more, once, to set up its storage.
- **Wi-Fi:** WPA3, WPA2 with protected management frames, and enterprise networks (schools, offices, eduroam) with a user name and password. Flint remembers the login server's certificate and refuses to give your password to another one.
- **The clock is set securely** (NTS): the time server proves who it is, and nobody on the way can change its answer.
- **IPv6** addresses and DNS servers set themselves up.
- **Sound and NVIDIA drivers** are in the image. NVIDIA cards use the open nouveau driver.
- **Time zones:** `flint-setup` takes a city.
- **The shell:** `trap`, aliases, `set -euo pipefail`, arrays and `[[ ]]`.
- **Colours** in the prompt, the boot messages, `ls` and `pkg`. `NO_COLOR=1` turns them off in programs.
- **`credits`** says who made it.
- **All of glibc's functions.** The part of Flint that runs programs made for other distros now has all 3,622 functions and variables that glibc 2.39 offers to new programs. Thousands of calls are compared with the real glibc on every change.

## Known gaps

- Hardly tested on real hardware, NVIDIA cards least of all. Reports are very welcome in Issues.
- No Secure Boot. Wi-Fi logins with a personal certificate (EAP-TLS) don't work.
- For programs made for glibc: locales are only C and UTF-8 ones with English names for days and months, `iconv` has no Chinese, Japanese or Korean character sets, libraries are never unloaded, and Sun's RPC and NIS, which glibc itself only keeps for very old programs, are not there.
- The packaged Firefox is 136, which gets no security updates.

## Third-party parts

Flint's own code is MIT. The images also contain Ubuntu's build of the Linux kernel (`7.0.0-42.42~24.04.1`, GPL-2.0) and device firmware under its vendors' licenses. Kernel source: https://launchpad.net/ubuntu/+source/linux-hwe-7.0

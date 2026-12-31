# Flint Linux 1.3

Flint's own kernel, a desktop, and 150 new programs.

Flint is a Linux distro whose bootloader, C library, init, shell, core tools, networking, TLS and package manager are written from scratch in Rust. The kernel is Linux: the source from kernel.org with Flint's own patches and settings, no longer Ubuntu's build.

**Early development: try it on a spare USB stick or in a VM, not on a machine you depend on.** The new kernel has only run in QEMU so far. If your computer does not start with it, please write to flintlinux@gmail.com; [Flint 1.2](https://github.com/visinlevunor-ship-it/flint-linux/releases/tag/v1.2) has Ubuntu's kernel.

## Which file

| File | What it is |
|---|---|
| `flint-1.3-live.iso`, `.img` | Saves nothing. To look around, or to run `flint-install`. |
| `flint-1.3-persistent.iso.zip`, `.img.zip` | Keeps your files, settings and packages. Unzip it first. |

Copy any of them onto a [Ventoy](https://www.ventoy.net) stick and pick it from the menu, or write one to a stick of its own, which **erases that stick**:

```sh
sudo dd if=flint-1.3-live.img of=/dev/sdX bs=1M conv=fsync   # check the device name first
```

Or in QEMU:

```sh
qemu-system-x86_64 -m 1G -machine q35 -bios /path/to/OVMF.fd -drive file=flint-1.3-live.img,format=raw
```

You need a 64-bit UEFI PC with Secure Boot turned off. Log in as `root` with the password `flint`. This password is public: change it with `flint-setup` before putting an installed system on a network. Check your download against `SHA256SUMS`.

## New

- **linux-gravel**, Flint's own kernel: Linux 7.3.11 from kernel.org with two small patches of our own (programs wake up on time, and take shorter turns on a busy processor) and our own settings. Compared with 1.2, Flint starts faster (0.8 to 0.95 seconds to the login prompt instead of about 1.5, in QEMU) and uses less memory. [How it is made, and how it compares with Zen](https://github.com/visinlevunor-ship-it/flint-linux/tree/main/kernels/gravel).
- **A desktop.** `flint-install` asks whether you want dwm, how it should look and in which theme. It works without a network.
- **`pkg config`** changes how programs look while they run: `pkg config dwm install theme ocean`, `pkg config dwm set gaps 10`, colors, gradients and wallpaper. If you mistype a command, `pkg` asks whether you meant the right one. [All of it](https://github.com/visinlevunor-ship-it/flint-linux/blob/main/docs/config.md).
- **150 new programs** in the package repository, built from source on GitHub. 1.2 can install them too.
- **Other kernels:** `pkg kernels install ubuntu` (or `zen`, `lts`) adds one to the boot menu.
- **Smaller images:** the live `.img` is about 300 MB, 50 MB less than before.
- `pkg upgrade` copes with files that moved from one package to another.

## Updating from 1.2

Run `flint-update`, then restart. It brings the new kernel too. To be able to go back, run `pkg kernels install ubuntu` first: Ubuntu's kernel then has its own entry in the boot menu.

## Known gaps

- Hardly tested on real hardware, NVIDIA cards least of all.
- No Secure Boot. Wi-Fi logins with a personal certificate (EAP-TLS) don't work.
- For programs made for glibc: locales are only C and UTF-8 ones with English names for days and months, `iconv` has no Chinese, Japanese or Korean character sets, libraries are never unloaded, and Sun's RPC and NIS, which glibc itself only keeps for very old programs, are not there.
- The packaged Firefox is 136, which gets no security updates.

## Third-party parts

Flint's own code is MIT. The images also contain the Linux kernel (GPL-2.0; source: https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-7.3.11.tar.xz, with the patches, settings and build script in `kernels/gravel`), device firmware under its vendors' licenses, and dwm, st, dmenu, X.Org and the JetBrains Mono font as packages.

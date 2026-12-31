<div align="center">

<img src="docs/assets/banner.png" alt="Flint Linux" width="800">

**A Linux distro with its entire userland written from scratch in Rust.**

The kernel is Linux: kernel.org's source with Flint's own patches and settings, called
[linux-gravel](kernels/gravel). Everything else (bootloader, init, shell, core tools, package
manager, networking, TLS, installer) is Flint's own code.

[![Patreon](https://img.shields.io/badge/Patreon-support%20Flint-f96854?logo=patreon&logoColor=white)](https://www.patreon.com/c/FlintLinux/membership)
![version](https://img.shields.io/badge/version-1.3-orange)
![status](https://img.shields.io/badge/status-early%20development-yellow)

<img src="docs/assets/flint.gif" alt="Flint boots, installs fastfetch and runs it" width="720">

*In real time, in QEMU: boot, log in, `pkg install fastfetch`, `fastfetch`.*

</div>

---

## Why Flint

- **Light.** About 160 MB after boot, as fastfetch counts it in QEMU, most of it the Linux kernel; Flint's
  own processes take under 4 MB. Real hardware with GPU and Wi-Fi drivers will use more. The
  base system is one static binary, `/bin/flint` (plus `su` and `passwd`).
- **No musl, no glibc.** Flint's programs run on **flint-libc**, its own C library, written in
  Rust: from `_start` and the allocator to threads, DNS and the panic unwinder.
- **Starts in about 1.5 seconds**, from the kernel to the login prompt (in QEMU).
- **Boots anywhere**, from Ventoy too. Its own UEFI bootloader, and drivers load automatically for whatever
  hardware it finds, including AMD and Intel graphics.
- **Online by itself.** Wired networks work with no setup, and Wi-Fi works with WPA2,
  WPA3 and enterprise logins (schools, offices). Flint has its own DHCP, DNS, Wi-Fi security and
  TLS code, with hardware AES.
- **Your USB stick keeps your stuff.** Packages, files and settings survive reboots.
- **Installs next to your other OS**, or takes over the whole disk.
- **Updates in one command.** `flint-update` updates the system and every package.
- **Signed packages.** Packages come over HTTPS, and the package lists are Ed25519-signed.
  Kernels are packages too: `ubuntu`, `zen` and `lts`.
- **A desktop if you want one.** `flint-install` sets up dwm, also without a network, and
  [`pkg config`](docs/config.md) changes its colors, gradients, wallpaper and gaps while it runs.

## Try it

You need a 64-bit PC with UEFI, with **Secure Boot turned off**.

**Download** an image from the [releases](https://github.com/visinlevunor-ship-it/flint-linux/releases):
*live* saves nothing, *persistent* keeps your files and packages. Copy it onto a
[Ventoy](https://www.ventoy.net) stick, or write it to a stick of its own as in step 2.

**Or build it yourself:**

**1. Build the image.** This works on FreeBSD or Linux.

```sh
rustup target add x86_64-unknown-linux-musl x86_64-unknown-uefi
rustup component add rust-src
cargo build --release --workspace --target x86_64-unknown-linux-musl
(cd rt   && cargo build --release --target x86_64-unknown-linux-musl)
rt/flint-glibc/build.sh rt/target/glibc    # the loader for programs built for glibc
(cd boot && cargo build --release --target x86_64-unknown-uefi)
cargo build --release -p flint-mkimage -p flint-pkg

image/fetch-kernel.sh     # linux-gravel + firmware, checksummed
image/fetch-packages.sh   # the desktop, for flint-install (optional)
image/build-disk.sh       # -> target/flint.img
```

**2. Write it to a USB stick.** This erases the stick.

```sh
dd if=target/flint.img of=/dev/da0 bs=1m    # FreeBSD (geom disk list)
dd if=target/flint.img of=/dev/sdX bs=1M    # Linux   (lsblk)
```

**3. Boot from the stick.** The boot menu key is usually F12, F10 or Esc.
Log in as `root` with the password `flint`, then run `flint-setup`. It asks for your user name,
both passwords, the computer's name, the time zone and a Wi-Fi network.

**A live image** keeps nothing, and it is quicker to write and to boot:

```sh
image/build-disk.sh --live    # -> target/flint-live.img (+ target/flint-live.iso with xorriso)
```

- It is only as big as its files (about 350 MB), with no data partition, and it never makes
  one, so nothing on it is sized to the stick.
- Every boot menu entry says **Live** and boots with `flint.live=1`. The stick is mounted
  read-only, and everything you change lives in RAM and is gone after a reboot. The login
  banner says so too.
- `flint-update` and `pkg kernels` won't change the stick in a live session. `pkg install`
  works, until the next reboot.
- `flint-install` works from it, and the installed system gets the normal boot menu.
- The `.iso` is a hybrid image for UEFI. Write it to a USB stick like the `.img`, or attach it
  to a VM as a disk. It needs `xorriso`; without it you get only the `.img`. Booted as a
  CD/DVD (`-cdrom`), Flint starts but can't find its drivers, so use it as a disk.

Or try it in a VM:

```sh
qemu-system-x86_64 -m 1G -machine q35 -bios /path/to/OVMF.fd -drive file=target/flint.img,format=raw
```

## Using it

```sh
net wifi scan                     # Wi-Fi (a cable just works)
net wifi connect "My Network"
net wifi connect eduroam --user me@school.edu
net                               # status

pkg install zsh neovim ripgrep    # install software
pkg upgrade                       # upgrade packages
flint-update                      # update everything, base system included

pkg config dwm                    # its configurations, themes and settings
pkg config dwm set gaps 10        # change one (more: docs/config.md)
pkg kernels                       # list kernels
pkg kernels install zen           # add one (it gets its own boot menu entry)
pkg kernels default zen           # make it the default

flint-install                     # put Flint on a disk
flint-setup                       # user, passwords, name, time zone, Wi-Fi (as root)

suspend                           # and /sbin/poweroff, /sbin/reboot: no root needed in the power group
```

- **Closing the lid suspends**, unless an external monitor is connected. Set `lid=ignore` in
  `/etc/flint/power` to turn that off.
- **The clock is set from the network** at boot and every 6 hours, from servers that
  prove who they are (NTS). They are listed in `/etc/flint/time`.
- **Screen brightness:** the `video` group (the `flint` user is in it) may set the
  backlight, so `pkg install brightnessctl` works without root.
- **USB sticks and SD cards are mounted** at `/media/LABEL` when plugged in. Run
  `umount /media/LABEL` before pulling one out.

The [package repository](https://github.com/visinlevunor-ship-it/flint-packages) has about 200
packages, including **zsh, bash, neovim, tmux, git, curl, openssh, rsync, ripgrep, fd, bat, eza,
fzf, zoxide, jq, btop, htop** and **fastfetch**.

`flint-install` asks which disk to use, whether you want a desktop (dwm, with a theme) or just the
terminal, and gives you two choices for the disk:

- **Free space:** Flint adds two partitions and doesn't touch the existing ones, so it can
  sit next to FreeBSD or Windows.
- **Whole disk:** the disk is erased, after you type its name to confirm.

The boot menu is `\FLINT\BOOT.CFG` on the stick, a plain text file you can edit on any computer.
To boot without saving anything to the stick, pick **Flint Linux Live** in the boot menu.

## What's inside

| | |
|---|---|
| **Boot** | `flint-boot` (UEFI loader with a menu) · `init` (PID 1, supervises services) · `modload`/`devd` (drivers, hotplug) |
| **Shell & tools** | `sh` (job control, history, Tab, Ctrl-R, `trap`, aliases, `set -euo pipefail`, arrays, `[[ ]]`) · `ls cat grep sed awk find vi less` and more (`flint --list`) |
| **Users** | `login` · `su` · `passwd` (PBKDF2 password hashes) · `flint-chkpwd` (for screen lockers) |
| **Network** | `netd` (DHCP, IPv6, Wi-Fi with WPA2, WPA3 and enterprise logins) · `net` · `ping` · `fetch` (HTTP/HTTPS) |
| **System** | `pkg` · `flint-install` · `flint-update` · `flint-setup` · `powerd` (lid, suspend) · `loginctl` · `timesync` (NTS, SNTP) · `xdg-open` · `gzip` |
| **Crypto** | SHA-2, HMAC, PBKDF2, AES-GCM (AES-NI), X25519, Ed25519, HKDF, TLS 1.3, all in pure Rust |
| **C library** | `flint-libc`: start-up, malloc, files, threads, signals, processes, sockets, DNS, math, unwinder |
| **glibc programs** | `flint-glibc`: a dynamic loader and `libc.so.6` in one, on flint-libc, so binaries built for glibc (Firefox, Java, Minecraft) run |

## Status

**1.3, early development.** Flint is tested in QEMU, and reports from real hardware are very welcome.

Not there yet:
- NVIDIA at full speed: cards use the open nouveau driver, and nobody has reported trying it on a
  real one yet.
- Programs built for glibc: Firefox, Java, Qt programs (Prism Launcher) and Mesa's OpenGL
  run, and every function of glibc 2.39 is there. Locales other than English are not.

## Docs

- [Design](docs/design.md): how booting, drivers, persistence, networking and the one-binary layout work
- [Packages](docs/packages.md): `pkg`, running your own signed repository, how packages are kept safe
- [flint-packages](https://github.com/visinlevunor-ship-it/flint-packages): the package repository, and the recipes (ports) that build it
- [Testing](docs/testing.md): unit, pty and QEMU tests

## Contact

Questions, bugs, or a report from real hardware: [flintlinux@gmail.com](mailto:flintlinux@gmail.com), or open an
[issue](https://github.com/visinlevunor-ship-it/flint-linux/issues).

## Support

If you like where Flint is going, you can back it on
[Patreon](https://www.patreon.com/c/FlintLinux/membership).

## License

MIT

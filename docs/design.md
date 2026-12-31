# Design

How Flint fits together. For using it, see the [README](../README.md).

## One binary

Every Flint program lives in `/bin/flint`, which picks what to run by the name it was started
as. `sh`, `ls`, `pkg`, `init`, `net`, `ping` and the rest are links to it, and `flint --list`
shows them all. This keeps Flint small on disk and means one build covers everything.

`su`, `passwd` and `flint-chkpwd` are separate binaries because they are setuid root. `/bin/flint` must never
be setuid, because then it would run every program as root.

## Booting

1. **`flint-boot`** (UEFI) reads `\FLINT\BOOT.CFG` and shows the menu. The menu has a
   timeout, a default entry, reboot and firmware-setup entries. See the comments in
   `image/boot.cfg` for the format.
2. The loader starts the kernel through the firmware's LoadImage/StartImage, so the kernel's
   EFI stub does the rest. The initramfs images (`BASE.IMG` + `EARLY.IMG`) are joined in
   memory and handed to the kernel through the LoadFile2 protocol that Linux looks for.
3. The boot partition's GPT UUID goes on the kernel command line as `flint.esp=`. That is how
   `mountboot` finds the right stick even when several are plugged in.
4. **`init`** runs `/etc/flint/boot` (commands in order), then starts the services in
   `/etc/flint/services`. Services can respawn (with backoff) or run once. Neither file allows
   shell syntax or quoting. `init --check DIR` validates them without booting. Packages add
   services as `/etc/flint/services.d/*.conf` files in the same format. A broken file, or one
   that reuses a service name, is left out whole and logged, and the rest still start. Booted with
   `quiet`, as from the normal menu entries, what services say goes to `/run/flint/log` instead of the
   screen.

## Drivers

The kernel and modules are Ubuntu's: a well-tested build with drivers for nearly every PC.
`flint-mkimage drivers` picks modules by path from `image/drivers.conf`. It follows their
dependencies, includes the firmware each one declares (the newest version that exists), and
writes `modules.dep` and `modules.alias` itself.

Drivers are split so they cost almost no RAM:

| Where | What | Lines in `drivers.conf` |
|---|---|---|
| `\FLINT\EARLY.IMG` (in RAM, ~6 MB) | what is needed to find the boot partition: storage, USB, FAT, ext4, overlay | `early` |
| `\FLINT\DRIVERS\` (on the boot partition) | every other module, and all firmware | the rest |

Once the root filesystem is set up, `modload --attach` bind-mounts the DRIVERS tree read-only
over `/lib/modules` and `/lib/firmware`. A driver then takes memory only when it is loaded.
With this layout a booted system uses about 16 MB for the unpacked initramfs, down from 148 MB
in 0.7.

Measured in QEMU after boot (`free`): 86 MB used in total. Of that, the base system in RAM is
16 MB, Flint's running programs take 4.7 MB (AnonPages), and nearly all the rest is the kernel:
its code and data, and slab. Real machines load more drivers (amdgpu, Wi-Fi), so they will use
more; this has not been measured yet.

`devd` handles hotplugged devices (USB) and the kernel's own module requests.

Graphics:
- AMD and Intel GPUs get their drivers and firmware.
- NVIDIA cards get the open `nouveau` driver with its GSP firmware. Nobody has reported trying it on
  a real card yet; `/etc/flint/modules.blacklist` turns it off, and the firmware's framebuffer
  (`simpledrm`) is used instead.

## Disks and persistence

- **Boot partition:** FAT32, holding the bootloader, kernels, images and drivers.
- **Data partition:** ext4.
- Both are formatted by Flint's own code (`flint-disk`), which also writes GPT.

On the first boot from a USB stick, the free space on the stick becomes the data partition.
After that, init mounts the data partition and switches to an overlay root:

- **Lower layer:** the base system, from RAM.
- **Upper layer:** the data partition.

The first boot after an update moves copies of the base system's own programs from the data
partition to `root/replaced/` on it, because they would hide the new ones. Files of installed
packages stay.

Everything you change goes to the data partition. The base system itself is never modified, so
`flint-update` can replace it without touching your data. On shutdown, init remounts the data
partition read-only first, so it is always clean.

**Live sessions** (`flint.live=1` on the kernel command line; the "Live" menu entry, and
every entry of the live image from `image/build-disk.sh --live`) skip all of this. No data
partition is looked for or made, `mountboot` mounts the boot partition read-only (drivers and
firmware are still read from it), and `flint-update` and `pkg kernels` refuse to change it.
Everything written stays in RAM. The older `flint.persist=0` means the same. The live image
carries the normal boot menu as `\FLINT\INSTALL.CFG`, and `flint-install` uses it.

## Power, time and removable disks

- **`powerd`** (a service, as root) suspends when the lid closes: it reads the input device
  with the SW_LID switch. It doesn't suspend when an external display is connected, or in the
  first 30 seconds after starting or waking up, and `lid=ignore` in `/etc/flint/power` turns
  it off. It also listens on `/run/flint/power.sock` (`root:power`, mode 0660, and every
  sender checked with SO_PEERCRED), so members of the `power` group can run `poweroff`,
  `reboot` and `suspend` without being root.
- **`loginctl suspend|reboot|poweroff`** does the same through powerd, for desktop programs
  written for systemd-logind. There is no hibernate.
- **`timesync`** (a service) sets the clock at boot and every 6 hours, with NTS (Network Time Security):
  the server proves who it is with a certificate, which has to lead to one of ten well-known
  authorities, and signs every answer. If the network blocks that, it falls back to plain SNTP
  until a secure server has answered once. With only `nts` lines in `/etc/flint/time` there is no
  fallback. A reply counts only if it answers our request (origin timestamp), comes from a
  synchronised server (stratum 1 to 15), and gives a time between 2026-12-01 and 2100.
- **`devd`** mounts partitions of removable disks at `/media/LABEL`, with `nosuid,nodev,noexec`,
  owned by uid 1000. It never touches the boot disk. Labels are reduced to safe names, so a
  label can't point outside `/media`. When the device goes away it is unmounted lazily.

## Kernels and updates

- **Kernels** are packages (`linux-zen`, `linux-lts`, `linux-upstream`, built by
  `ports/kernels/build.sh` in [flint-packages](https://github.com/visinlevunor-ship-it/flint-packages)). `pkg kernels` copies each one to `\FLINT\KERNELS\NAME\`, puts its
  modules beside the others in `\FLINT\DRIVERS\modules\`, and adds a boot menu entry.
- **The base system** is four packages: `flint-system`, `flint-kernel`, `flint-firmware` and
  `flint-gpu-firmware`. `flint-update` upgrades them and every other package, then copies what
  changed to the boot partition. The images are copied before the kernel that needs them.

## Networking

All of the networking code is Flint's own:
- netlink, and a DHCP client on a packet socket
- a DNS resolver
- nl80211 for Wi-Fi
- the WPA2 and WPA3 handshakes, and the enterprise login (EAP) with its own TLS 1.2 client

The kernel, or the Wi-Fi card, encrypts the frames. Wired links get a lower route metric than
Wi-Fi, so a cable wins when both are up. Saved Wi-Fi networks live in `\FLINT\NETWORKS` on the
boot partition.

Wi-Fi support: open networks, WPA2-Personal, WPA3-Personal, and enterprise networks (802.1X, as
in schools and offices) with a user name and password: PEAP with MS-CHAPv2, and TTLS with
MS-CHAPv2 or PAP. The login goes through TLS 1.2. The certificate of the login server is
remembered from the first login, and a different one is refused later, so somebody else's access
point with the same name cannot collect passwords.
Not supported: WEP, WPA1, enterprise networks with 192-bit keys, and logins with a personal
certificate (EAP-TLS).

`fetch` and `pkg` use Flint's own TLS 1.3 client, with AES-128-GCM and X25519. When the CPU
has AES-NI and PCLMULQDQ, encryption runs at about 600 MB/s per core; in software it is about
20 MB/s.

## Accounts

Passwords are hashed with PBKDF2-HMAC-SHA256: 100,000 iterations and 16 random salt bytes.
They are stored in `/etc/shadow` (mode 0600) as
`$flint1$<iterations>$<salt hex>$<hash hex>`. An empty field, or one starting with `!` or `*`,
is a locked account.

## Own C library: flint-libc

Every Flint program runs on **flint-libc** (`crates/flint-libc`), Flint's own C library,
written in Rust. There is no musl (or glibc) in the userland since 1.0.

It provides what Rust's standard library calls on Linux, with musl's calling conventions and
struct layouts, so the programs are built for Rust's `x86_64-unknown-linux-musl` target and
link against flint-libc instead of musl, with no other change:

- program start (`_start`, constructors), thread-local storage and errno;
- an allocator: 64 KiB spans per size class, returned to the kernel when empty;
- files, directories, `realpath`, sockets, terminals and time (through the vDSO);
- threads (`pthread_*`), signals, `fork`/`exec`/`posix_spawn`;
- `getaddrinfo` (numeric, `/etc/hosts`, DNS over UDP), `getpwuid_r`;
- the math `awk` uses (sin, cos, exp, log, pow, atan2), tested against glibc to within 2 ulp;
- the unwinder (`_Unwind_*`): DWARF call-frame information, so panics unwind and `init` can
  catch them.

Rust's own linker, `rust-lld`, links everything, so the build needs no C toolchain on Linux or
FreeBSD. The thread control block uses glibc's layout (`%fs:0` self pointer, `%fs:0x28` stack
guard), which flint-glibc builds on.

## Programs built for glibc: flint-glibc

Most Linux software ships built for glibc: Firefox, Java, Steam. `flint-glibc`
(`rt/flint-glibc`) runs it without glibc. It is one shared object, built on flint-libc, that
is both the dynamic loader and the C library, installed where those programs look for their
interpreter: `/lib64/ld-linux-x86-64.so.2`.

- **Loader.** It relocates itself, maps the program's libraries (`RPATH`, `LD_LIBRARY_PATH`,
  `RUNPATH`, then the usual directories), binds symbols with glibc's version rules, runs
  constructors in dependency order, and provides `dlopen`, `dlsym` (with `RTLD_NEXT`),
  `dladdr`, `dl_iterate_phdr` and thread-local storage (static, with room for libraries
  opened later). It answers for `libc.so.6`, `libm.so.6`, `libpthread.so.0`, `libdl.so.2`,
  `librt.so.1`, `libresolv.so.2` and the rest itself, whatever symbol version is asked for.
- **glibc's ABI.** Structures programs see are laid out as glibc's: `FILE` (so the `getc`
  macros work), mutexes and condition variables, `jmp_buf` and `ucontext_t`, `struct pthread`'s
  thread id, the ctype tables, `regex_t`, `glob_t`, `FTS`. Variables a program copies
  (`environ`, `optind`, `timezone`) are found and used in place.
- **Interposition.** A program may bring its own `malloc` (Firefox does): flint-glibc uses it
  for memory the program frees, and its own allocator for everything else.
- **Coverage.** stdio and `printf`/`scanf` (checked against glibc's output), locales (C and
  UTF-8), translations (`gettext`), time zones (TZif files and POSIX rules), libm (exact or within about an ulp, checked
  against glibc and against arbitrary precision), DNS and the resolver interface, `getifaddrs`
  over netlink, users and groups, `getopt`, `glob`, `fnmatch`, POSIX regular expressions
  (leftmost-longest), `fts`, `syslog`, `obstack`, `argp`, thread cancellation, robust and priority-inheriting mutexes,
  `libmvec`, and `libthread_db`, with which gdb sees threads. It has every function and variable
  that glibc 2.39 offers to new programs (3,622). What glibc keeps only for programs built many
  years ago is there too, except Sun's RPC and NIS. `tests/glibc` runs the same programs on the
  real glibc and on this one, and compares what they print. A function it does not have stops the
  program with `flint-glibc: NAME is not implemented yet`; `FLINT_LD_DEBUG=1` lists them all
  at start.
- **Not like glibc.** `dlclose` never unloads a library, `dlmopen` has only one namespace, and the
  only locales are C and UTF-8 ones, with English names of days and months. Text is UTF-8 in
  the C locale too, where glibc knows only ASCII.

The libraries those programs need (GTK and the like) are packaged from Ubuntu's archive,
pinned by checksum, and installed in `/usr/lib/x86_64-linux-gnu`, which Flint's own
programs never use.

`flint-rt` (in `rt/`) is smaller still: raw syscalls, `_start`, a heap and panics, for
programs that need no C library at all.

## Versioning

`VERSION` holds `MAJOR.MINOR`:
- A rewrite of a component, or any major architectural change, bumps MAJOR.
- Everything else bumps MINOR.

`flint-version` prints the version with the git hash.

## Source layout

```
crates/flint-apps      the flint binary: dispatches to every program by name
crates/flint-core      shared code
crates/flint-auth      accounts and password hashes
crates/flint-init      init (PID 1)
crates/flint-power     poweroff / reboot / halt
crates/flint-login     getty + login
crates/flint-passwd    passwd (setuid)
crates/flint-su        su (setuid)
crates/flint-chkpwd    checks the caller's own password, for screen lockers (setuid)
crates/flint-sh        shell
crates/flint-box       core tools
crates/flint-pkg       package manager
crates/flint-gzip      DEFLATE and gzip
crates/flint-disk      GPT, FAT32 and ext4 formatting
crates/flint-setup     flint-install, flint-update
crates/flint-dev       driver loading, mountboot, the persistent root
crates/flint-net       netd, net, ping: DHCP, Wi-Fi (nl80211, WPA2, WPA3, enterprise), secure time
crates/flint-crypto    SHA-2, X25519, Ed25519, P-256, P-384, RSA, AES-GCM, HKDF, certificates
crates/flint-web       DNS, TLS 1.3 client, HTTP downloads, fetch
crates/flint-mkimage   host tool: initramfs, drivers, disk images
crates/flint-libc      Flint's C library (replaces musl) and unwinder
boot/                  flint-boot, the UEFI bootloader (separate workspace)
rt/                    flint-rt, libc-free programs and flint-glibc (separate workspace)
packages/              example package sources
image/                 build scripts, boot menu, driver list, default /etc
tests/                 pty and QEMU end-to-end tests
```

`.cargo/config.toml` makes builds for `x86_64-unknown-linux-musl` link with `rust-lld` and
none of the musl files that come with that target. If your Rust install has no `rust-lld`, set
`CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=ld.lld` (FreeBSD's base system has it).

## Desktop support

Flint has no systemd, but Wayland desktops (such as crywm) expect a few of its pieces:

- **`login`** creates `/run/user/UID` (owned by the user, mode 0700, on the /run tmpfs) and sets
  `XDG_RUNTIME_DIR`, where Wayland, PipeWire and D-Bus put their sockets. It checks the
  directory is a real directory with the right owner and mode, and leaves the variable unset
  otherwise.
- **`devd`** gives the `audio` group `/dev/snd/*`, as it gives `video` the GPU and `input` the
  input devices.
- **`devd`** also passes every device event on to netlink group 4 once it has dealt with it
  (driver loaded, permissions set). That is where libudev-zero listens, so libinput in a
  compositor sees mice, keyboards and monitors plugged in after it started.
- **`flint-chkpwd`** (setuid root) lets a screen locker check the user's password without
  reading `/etc/shadow`. It takes no arguments and only checks the password of the user who
  runs it, read from stdin. Attempts are one at a time per user and a wrong one costs 2
  seconds. Exit 0 means right, 1 wrong.
- **`xdg-open`** opens URLs, folders and files with the first installed program for their kind,
  from `~/.config/flint/open`, then `/etc/flint/open`, then a built-in list.

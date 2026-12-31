# linux-gravel

Flint's own kernel flavor: the newest long-term Linux (6.18) with Zen's desktop tuning, built
by Clang with ThinLTO and `-O3` for x86-64-v3, at 1000 Hz with full preemption, and without
debugging and tracing code. The CPU vulnerability protections stay on.

**It needs an x86-64-v3 CPU** (about 2013 and newer: Intel Haswell, AMD Excavator, any Ryzen).
Older ones, and some newer Pentium and Celeron models, cannot start it.

- `patches/`: from [zen-kernel](https://github.com/zen-kernel/zen-kernel)'s `6.18/zen-sauce`
  branch, each with its author. 18 is ported to the current long-term release. Left out: Zen's
  memory reclaim change (the code around it has changed since) and its split-lock setting (it
  turns a protection off). These patches are GPL-2.0, like Linux.
- `config.base`: Arch Linux's `linux-lts` config. `gravel.config`: what gravel changes.
- `build.sh WORKDIR OUTDIR`: builds it, on Linux.

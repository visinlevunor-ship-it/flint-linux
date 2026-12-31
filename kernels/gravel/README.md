# linux-gravel

Flint's own kernel. The recipe is short:

1. the source of the newest stable Linux, as kernel.org publishes it, checked against its SHA-256
   (`version`),
2. Flint's own patches (`patches/`; each says what it changes and what it costs),
3. Flint's own settings: the kernel's defaults for a PC, the drivers `image/drivers.conf` asks for
   (`drivers.py` finds the setting for each) and `gravel.config`.

No other distro's patches or configuration are used. It is still Linux, written by thousands of
people; what is Flint's is the choice of what goes in, and the build.

Clang builds it with ThinLTO, with full preemption at 1000 Hz, and without debugging and tracing
code. The protections against CPU bugs stay on. It runs on every 64-bit PC.

`build.sh WORKDIR OUTDIR` builds it, on Linux. `compare.py` lists the drivers another kernel has and
this one does not.

## Compared with others

Measured on 2026-12-31 on three of GitHub's machines, nine rounds each, every kernel in the same virtual
machine: gravel 7.3.11 against Arch Linux's build of Zen 7.3.11. Each row says how much less (or more) time
gravel takes, from the worst to the best machine.

| | gravel, compared with Zen |
|---|---|
| Slowest wake-ups from a short sleep (1 in 100) | 53 to 55 % less |
| Switching between programs | 8 to 19 % less |
| Files | 5 to 15 % less |
| Starting programs | 4 to 16 % less |
| Messages between programs | 2 to 18 % less |
| System calls | 3 to 31 % less |
| Starting many programs at once | 1 % more to 11 % less |
| New memory, pure computing | the same |
| Usual wake-ups | 14 % more to 4 % less |
| Slowest frames on a busy machine (1 in 100) | **11 to 26 % more** |

No frame was late with either. Nothing here was measured on a real PC, and games were not tested. The
test is in `tests/kernels`, and `.github/workflows/bench.yml` runs it
([this run](https://github.com/visinlevunor-ship-it/flint-linux/actions/runs/53032817432)).

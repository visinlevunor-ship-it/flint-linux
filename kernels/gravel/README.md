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

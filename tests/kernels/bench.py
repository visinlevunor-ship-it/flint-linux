#!/usr/bin/env python3
"""Compare kernels: bench.py ROUNDS INITRD NAME=VMLINUZ NAME="VMLINUZ more words for its command line"...

Every round starts each kernel once in QEMU, in another order each time, so that a slow moment of the machine
does not always hit the same one. Prints the middle value of all rounds, how far they spread, and the
difference from the first kernel. A difference smaller than the spread means nothing.
"""
import os, re, statistics, subprocess, sys

rounds, initrd = int(sys.argv[1]), sys.argv[2]
kernels = dict(a.split("=", 1) for a in sys.argv[3:])
got, version = {k: {} for k in kernels}, {}
names = list(kernels)
for r in range(rounds):
    for name in names[r % len(names):] + names[:r % len(names)]:
        p = subprocess.run(["qemu-system-x86_64", "-enable-kvm", "-cpu", "host", "-smp", os.environ.get("CPUS", "3"), "-m", "2G", "-nographic", "-no-reboot", "-nic", "none",
                            "-kernel", kernels[name].split()[0], "-initrd", initrd, "-append", " ".join(["console=ttyS0 quiet panic=-1", *kernels[name].split()[1:]])],
                           capture_output=True, text=True, errors="replace", timeout=240, stdin=subprocess.DEVNULL)
        if "\nEND" not in p.stdout.replace("\r", ""):
            print(f"{name}, round {r + 1}: did not finish\n{p.stdout[-1500:]}")
            continue
        for problem in re.findall(r"cannot set .*", p.stdout):
            print(f"{name}: {problem}")
        version[name] = re.search(r"KERNEL (\S+)", p.stdout)[1]
        for test, value, unit in re.findall(r"RESULT (\S+) (\S+) (\S+)", p.stdout):
            got[name].setdefault((test, unit), []).append(float(value))
        print(f"round {r + 1}: {name} done", flush=True)
lines = ["test          unit " + "".join(f"{n:>24}" for n in names), "              " + "     " + "".join(f"{version.get(n, '?')[:22]:>24}" for n in names)]
for key in got[names[0]]:
    base, cells = None, ""
    for n in names:
        v = got[n].get(key, [])
        if not v:
            cells += f"{'-':>24}"
            continue
        mid = statistics.median(v)
        q = statistics.quantiles(v, n=4) if len(v) > 1 else [mid] * 3
        spread = (q[2] - q[0]) / 2 / mid * 100 if mid else 0
        diff = "" if base is None else f"{(mid / base - 1) * 100 if base else 0:+.0f}% "
        base = mid if base is None else base
        cells += f"{f'{mid:.4g} {diff}±{spread:.0f}%':>24}"
    lines.append(f"{key[0]:<14}{key[1]:<5}{cells}")
table = "\n".join(lines)
print(table)
if os.environ.get("GITHUB_ACTIONS"):
    print("::notice title=kernels::" + table.replace("%", "%25").replace("\n", "%0A"))

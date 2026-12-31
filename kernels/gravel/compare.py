#!/usr/bin/env python3
"""Which drivers another kernel has that this one does not?

  compare.py OTHER_KERNEL OUR_KERNEL DRIVERS_CONF

Both are directories with lib/modules/VERSION in them. Only what image/drivers.conf asks for
counts. A driver built into the kernel counts as there. Prints the missing ones.
"""
import glob, os, sys

other, ours, conf = sys.argv[1:]
want, skip = [], []
for line in open(conf):
    w = line.split("#")[0].split()
    if w and w[0] in ("module", "skip"):
        (want if w[0] == "module" else skip).append(w[1])


def modules(root):
    base = (glob.glob(f"{root}/lib/modules/*/kernel") or glob.glob(f"{root}/usr/lib/modules/*/kernel"))[0]
    found = {}
    for top, _, files in os.walk(base):
        for f in files:
            if ".ko" in f:
                found[f.split(".ko")[0].replace("-", "_")] = os.path.relpath(os.path.join(top, f.split(".ko")[0]), base)
    for line in open(os.path.join(base, "..", "modules.builtin")):
        name = os.path.basename(line.strip())[:-3].replace("-", "_")
        found.setdefault(name, "")
    return found


a, b = modules(other), modules(ours)
missing = sorted(p for n, p in a.items() if n not in b and p and any(p.startswith(w) for w in want) and not any(p.startswith(s) for s in skip))
print(f"{len([p for p in a.values() if p and any(p.startswith(w) for w in want) and not any(p.startswith(s) for s in skip)])} wanted there, {len(missing)} of them missing here")
print("\n".join(missing))

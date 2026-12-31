#!/usr/bin/env python3
"""Turn Flint's list of drivers (image/drivers.conf) into kernel settings.

  drivers.py LINUX_SOURCE DRIVERS_CONF > drivers.config

drivers.conf names modules by where they are in the kernel's source ("module drivers/net/"). The
Makefiles there say which setting builds which file (obj-$(CONFIG_E1000E) += e1000e/), and the
Kconfig files say what kind of setting it is: a driver becomes a module (=m), a switch that opens a
directory of drivers is turned on (=y). Not every Makefile is that simple, so whatever the Kconfig files
in a wanted directory offer is taken as well. What does not fit an x86 PC drops out by itself when the
kernel's own `make olddefconfig` checks what each driver depends on.
"""
import os, re, sys

src, conf = sys.argv[1:]
want, skip = [], []
for line in open(conf):
    words = line.split("#")[0].split()
    if words and words[0] in ("module", "skip"):
        (want if words[0] == "module" else skip).append(words[1])
# Test and debugging modules, and drivers for boards that are no PC, are never wanted.
NEVER = re.compile(r"(^|_)(KUNIT|TESTS?|SELFTESTS?|TESTING|DEBUG|FAULT_INJECTION|EXAMPLE|SAMPLE|DUMMY|TORTURE|BENCHMARK)(_|$)")

kind = {}
offered = {}  # settings with a question of their own: name -> (where, is it a menu)
for top, dirs, files in os.walk(src):
    if top == src:
        dirs[:] = [d for d in dirs if d not in ("tools", "scripts", "Documentation", "samples")]
    if top == os.path.join(src, "arch"):
        dirs[:] = ["x86"]
    for f in files:
        if not f.startswith("Kconfig"):
            continue
        name, menu = None, False
        for line in open(os.path.join(top, f), errors="replace"):
            m = re.match(r"\s*(menu)?config\s+(\w+)", line)
            if m:
                name, menu = m[2], bool(m[1])
            elif name and (m := re.match(r"\s+(tristate|bool|def_tristate|def_bool)\b", line)):
                kind.setdefault(name, m[1].replace("def_", ""))
                if '"' in line and "debug" not in f:
                    offered.setdefault(name, (os.path.relpath(top, src) + "/", menu))


def fits(path, prefixes):
    return any(path.startswith(p) for p in prefixes)


def leads(path):
    """Is this a directory on the way to (or inside) one that is wanted?"""
    return fits(path, want) or any(w.startswith(path) for w in want)


chosen = {}


def read(folder):
    """One Makefile: every obj-$(CONFIG_X) line, with its continued lines."""
    for f in ("Kbuild", "Makefile"):
        path = os.path.join(src, folder, f)
        if os.path.exists(path):
            break
    else:
        return
    text = open(path, errors="replace").read().replace("\\\n", " ")
    for line in text.split("\n"):
        m = re.match(r"\s*obj-(?:y|m|\$\(CONFIG_(\w+)\))\s*[:+]?=\s*(.*)", line.split("#")[0])
        if not m:
            continue
        for item in m[2].split():
            is_dir = item.endswith("/")
            where = folder + item
            if is_dir:
                if not leads(where) or fits(where, skip):
                    continue
                read(where)
            else:
                where = re.sub(r"\.o$", "", where)
                if not where.startswith(folder) or not fits(where, want) or fits(where, skip):
                    continue
            if m[1] and not NEVER.search(m[1]):
                k = kind.get(m[1])
                if k == "tristate":
                    chosen[m[1]] = "m"
                elif k == "bool" and is_dir:
                    chosen[m[1]] = "y"


for top in sorted({w.split("/")[0] + "/" for w in want}):
    read(top)
for name, (where, menu) in offered.items():
    # Not in lib/ and crypto/: what is offered there are mostly tools for debugging the kernel.
    if where.startswith(("drivers/", "sound/", "net/", "fs/")) and fits(where, [w for w in want if w.endswith("/")]) and not fits(where, skip) and not NEVER.search(name):
        if kind[name] == "tristate":
            chosen.setdefault(name, "m")
        elif menu:
            chosen.setdefault(name, "y")
# Whole vendors of network cards are switches without a directory line of their own.
for name, k in kind.items():
    if name.startswith(("NET_VENDOR_", "WLAN_VENDOR_")) and k == "bool":
        chosen.setdefault(name, "y")
print("# Made by drivers.py from image/drivers.conf")
for name in sorted(chosen):
    print(f"CONFIG_{name}={chosen[name]}")
